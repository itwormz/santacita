//! Instants, spans, calendar values and zones over `jiff`, with the arithmetic
//! SantaCita needs. The exact text forms it stores and exchanges live one layer
//! up in [`wire`], so this module never asks a caller to pick a precision.
//! See `tests/time_compat.rs` for the golden wire formats.
pub mod wire;

use jiff::{SignedDuration as JSignedDuration, Timestamp as JTimestamp, tz};
use std::ops::{Add, Sub};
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
    pub(crate) fn from_micros(micros: i64) -> Option<Self> {
        JTimestamp::from_microsecond(micros).ok().map(Self)
    }
    /// Wraps an instant parsed or built by the wire layer.
    pub(crate) fn from_jiff(at: JTimestamp) -> Self {
        Self(at)
    }
    /// The underlying instant, for the wire layer's formatting.
    pub(crate) fn jiff(self) -> JTimestamp {
        self.0
    }
    /// Whole milliseconds since the Unix epoch (truncating).
    pub fn as_millis(self) -> i64 {
        self.0.as_millisecond()
    }
    /// Whole microseconds since the Unix epoch (floor), like
    /// `chrono::DateTime::timestamp_micros`.
    pub(crate) fn as_micros(self) -> i64 {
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
    /// Sub-second part in nanoseconds, `0..1_000_000_000`.
    pub(crate) fn subsec_nanos(self) -> u32 {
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
    pub(crate) fn from_utc(local: civil::DateTime) -> Option<Self> {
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
        /// The date `days` later (negative for earlier), or `None` outside the
        /// representable range. One verb covers yesterday, tomorrow and a walk
        /// over a span of days.
        pub fn add_days(self, days: i64) -> Option<Self> {
            let span = jiff::SignedDuration::from_hours(days.checked_mul(24)?);
            self.0
                .checked_add(span)
                .ok()
                .map(Self)
        }
        /// Pairs this date with a time of day.
        pub(crate) fn and_time(self, time: Time) -> DateTime {
            DateTime(self.0.to_datetime(time.0))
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
        /// Wraps a time of day parsed by the wire layer.
        pub(crate) fn from_jiff(time: jiff::civil::Time) -> Self {
            Self(time)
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
        /// Sub-second nanoseconds.
        pub fn nanosecond(self) -> u32 {
            self.0.subsec_nanosecond().cast_unsigned()
        }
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
        /// Wraps a civil datetime parsed by the wire layer.
        pub(crate) fn from_jiff(datetime: jiff::civil::DateTime) -> Self {
            Self(datetime)
        }
        /// The underlying civil datetime, for the wire layer's formatting.
        pub(crate) fn jiff(self) -> jiff::civil::DateTime {
            self.0
        }
        /// A date and a time of day together: the only way to build a civil
        /// datetime, and the reason it carries no field accessors of its own.
        pub fn from_parts(date: Date, time: Time) -> Self {
            Self(date.0.to_datetime(time.0))
        }
        /// The calendar date part.
        pub fn date(self) -> Date {
            Date(self.0.date())
        }
        /// The time-of-day part.
        pub fn time(self) -> Time {
            Time(self.0.time())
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
    /// The wall-clock time at an instant in this zone.
    pub fn to_local_datetime(&self, at: Timestamp) -> civil::DateTime {
        civil::DateTime(at.0.to_zoned_datetime(self.0.clone()).datetime())
    }
    /// The instant a civil datetime names in this zone. One call answers what
    /// chrono spread over `from_local_datetime().single()`, `.earliest()` and
    /// `FixedOffset::from_offset`: whether the local time is unique, one of two
    /// (a fold), or does not exist (a gap), and the offset before a gap so the
    /// stored local time can still be converted the way the Python line did.
    pub fn instant_at(&self, local: civil::DateTime) -> LocalInstant {
        let ambiguous = self.0.to_ambiguous_zoned_datetime(local.0);
        if let Ok(zoned) = ambiguous.clone().unambiguous() {
            return LocalInstant::Unique(Timestamp(zoned.timestamp()));
        }
        match ambiguous.offset() {
            jiff::tz::AmbiguousOffset::Fold { .. } => LocalInstant::Fold(Timestamp(
                ambiguous
                    .earlier()
                    .expect("a fold has an earlier instant")
                    .timestamp(),
            )),
            jiff::tz::AmbiguousOffset::Gap { before, .. } => LocalInstant::Gap(before.seconds()),
            jiff::tz::AmbiguousOffset::Unambiguous { .. } => {
                unreachable!("`unambiguous()` succeeded above")
            }
        }
    }
    /// The UTC offset in seconds at an instant, for the wire layer's `±HH:MM`.
    pub(crate) fn offset_at(&self, at: Timestamp) -> i32 {
        self.0.to_offset(at.0).seconds()
    }
}

/// What a civil datetime names in a zone: one instant, two (a fold), or none
/// (a gap). A gap carries the offset in effect before it, which is what the
/// Python line applied to a local time that fell into the skipped hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalInstant {
    /// The local time happens exactly once.
    Unique(Timestamp),
    /// The local time happens twice; this is the earlier instant.
    Fold(Timestamp),
    /// The local time does not exist; this is the offset before the gap.
    Gap(i32),
}

/// The IANA identifier, or `UTC` for a zone that has none.
impl std::fmt::Display for TimeZone {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0.iana_name().unwrap_or("UTC"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64, nanos: u32) -> Timestamp {
        Timestamp::from_jiff(
            JTimestamp::from_second(secs)
                .unwrap()
                .checked_add(JSignedDuration::from_nanos(i64::from(nanos)))
                .unwrap(),
        )
    }

    #[test]
    fn utc_datetime_round_trip() {
        let at = at(1_793_361_600, 123_456_000);
        let naive = at.to_utc_datetime();
        assert_eq!(naive.date().to_string(), "2026-10-30");
        assert_eq!(naive.date().year(), 2026);
        assert_eq!(naive.date().month(), 10);
        assert_eq!(naive.date().day(), 30);
        assert_eq!(naive.time().hour(), 12);
        assert_eq!(naive.time().minute(), 0);
        assert_eq!(naive.time().second(), 0);
        assert_eq!(naive.time().nanosecond(), 123_456_000);
        assert_eq!(Timestamp::from_utc(naive), Some(at));
    }

    #[test]
    fn madrid_single_rejects_gap_and_fold() {
        let gap = civil::DateTime::from_parts(
            civil::Date::from_ymd_opt(2026, 3, 29).unwrap(),
            civil::Time::from_hms_opt(2, 30, 0).unwrap(),
        );
        assert!(matches!(TimeZone::madrid().instant_at(gap), LocalInstant::Gap(_)));
        let fold = civil::DateTime::from_parts(
            civil::Date::from_ymd_opt(2026, 10, 25).unwrap(),
            civil::Time::from_hms_opt(2, 30, 0).unwrap(),
        );
        assert!(matches!(TimeZone::madrid().instant_at(fold), LocalInstant::Fold(_)));
        let noon = civil::DateTime::from_parts(
            civil::Date::from_ymd_opt(2026, 6, 15).unwrap(),
            civil::Time::from_hms_opt(14, 0, 0).unwrap(),
        );
        assert_eq!(
            TimeZone::madrid().instant_at(noon),
            LocalInstant::Unique(crate::time::wire::parse_rfc3339("2026-06-15T12:00:00Z").unwrap())
        );
        assert_eq!(
            TimeZone::madrid()
                .to_local_datetime(crate::time::wire::parse_rfc3339("2026-12-07T00:30:00Z").unwrap())
                .to_string(),
            "2026-12-07T01:30:00"
        );
    }

    #[test]
    fn to_local_earliest_gap_returns_none_and_fold_takes_the_earlier() {
        let gap = civil::DateTime::from_parts(
            civil::Date::from_ymd_opt(2026, 3, 29).unwrap(),
            civil::Time::from_hms_opt(2, 30, 0).unwrap(),
        );
        // A gap reports the offset in effect before it, here CET (+01:00).
        assert_eq!(TimeZone::madrid().instant_at(gap), LocalInstant::Gap(3_600));
        let fold = civil::DateTime::from_parts(
            civil::Date::from_ymd_opt(2026, 10, 25).unwrap(),
            civil::Time::from_hms_opt(2, 30, 0).unwrap(),
        );
        // Europe/Madrid fold: 02:30 occurs twice; earliest is CEST (+02:00).
        assert_eq!(
            TimeZone::madrid().instant_at(fold),
            LocalInstant::Fold(crate::time::wire::parse_rfc3339("2026-10-25T00:30:00Z").unwrap())
        );
    }

    #[test]
    fn duration_and_timestamp_math() {
        let base = Timestamp::from_millis(1_793_361_600_123).unwrap();
        assert_eq!(base.as_millis(), 1_793_361_600_123);
        let pause = SignedDuration::microseconds(1_500).unwrap();
        assert_eq!((base + pause) - base, pause);
        assert_eq!(base.checked_add_signed(pause), Some(base + pause));
        assert_eq!(base.checked_sub_signed(pause), Some(base - pause));
        assert_eq!(SignedDuration::days(1).unwrap().num_seconds(), 86_400);
        assert_eq!(SignedDuration::hours(2).unwrap().num_microseconds(), Some(7_200_000_000));
        assert!(SignedDuration::seconds(0).unwrap().is_zero());
    }

    #[test]
    fn signed_duration_abs_and_millis() {
        let back = SignedDuration::milliseconds(-1_500).unwrap();
        assert_eq!(back.num_milliseconds(), -1_500);
        assert_eq!(back.abs().num_milliseconds(), 1_500);
        assert_eq!(SignedDuration::seconds(2).unwrap().num_milliseconds(), 2_000);
        assert_eq!(SignedDuration::microseconds(-2_500).unwrap().abs().num_microseconds(), Some(2_500));
        assert_eq!(SignedDuration::minutes(1).unwrap().num_seconds(), 60);
        assert_eq!(SignedDuration::minutes(-5).unwrap().num_seconds(), -300);
    }

    #[test]
    fn civil_datetime_checked_sub_signed() {
        let dt = civil::Date::from_ymd_opt(2026, 3, 29)
            .unwrap()
            .and_time(civil::Time::from_hms_opt(2, 30, 0).unwrap());
        let one_min = SignedDuration::minutes(1).unwrap();
        assert_eq!(
            dt.checked_sub_signed(one_min).map(|v| v.to_string()),
            Some("2026-03-29T02:29:00".to_owned())
        );
    }

    #[test]
    fn available_names_are_sorted_iana_ids() {
        let names = TimeZone::available_names();
        assert!(names.contains(&"Europe/Madrid".to_owned()));
        assert!(names.contains(&"Atlantic/Canary".to_owned()));
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn timezone_name_returns_iana_id() {
        assert_eq!(TimeZone::madrid().to_string(), "Europe/Madrid");
        assert_eq!(TimeZone::canary().to_string(), "Atlantic/Canary");
        assert_eq!(TimeZone::get("Europe/Madrid").unwrap().to_string(), "Europe/Madrid");
        assert_eq!(TimeZone::get("Not/AZone"), None);
        assert_eq!(TimeZone::get(""), None);
    }

    #[test]
    fn civil_date_and_time_parts() {
        let date = civil::Date::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(date.to_string(), "2026-12-07");
        assert_eq!(date.add_days(1).unwrap().to_string(), "2026-12-08");
        assert_eq!((date.year(), date.month(), date.day()), (2026, 12, 7));
        let dt = date.and_time(civil::Time::MIN);
        assert_eq!(dt.date(), date);
        assert_eq!(dt.time().to_string(), "00:00");
    }
}
