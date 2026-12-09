//! Permanent compatibility test for the time layer: every expected string
//! below is the exact `chrono`/`chrono-tz` wire format recorded before the
//! migration (see the removed `tests/golden_record.rs`). No `chrono` is
//! linked here — only hardcoded golden literals.
//!
//! Formats are exercised through the verbs other crates use (`store_stamp`,
//! `rfc3339_auto`, `zoned_stamp`, the parsers) rather than through precision
//! helpers, so the golden strings pin the contract, not an internal detail.
use ceh_core::{time::{civil, LocalInstant, SignedDuration, Timestamp, TimeZone}, wire};
use serde::{Deserialize, Serialize};

/// Helper mirroring `chrono::DateTime<Utc>`'s serde: an RFC 3339 string with
/// an AutoSi fraction and a `Z` suffix.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct S(Timestamp);

fn at(secs: i64, nanos: u32) -> Timestamp {
    let base = wire::rfc3339_auto(&Timestamp::from_millis(secs * 1_000).unwrap());
    let base = base.strip_suffix("+00:00").unwrap();
    let text = if nanos == 0 {
        format!("{base}Z")
    } else {
        format!("{base}.{nanos:09}Z")
    };
    wire::parse_rfc3339(&text).unwrap_or_else(|| panic!("bad epoch {secs}"))
}

fn local(year: i32, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> civil::DateTime {
    civil::DateTime::from_parts(
        civil::Date::from_ymd_opt(year, month, day).unwrap(),
        civil::Time::from_hms_opt(hour, minute, second).unwrap(),
    )
}

#[test]
fn rfc3339_auto_matches_chrono_to_rfc3339() {
    assert_eq!(wire::rfc3339_auto(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
    assert_eq!(wire::rfc3339_auto(&at(0, 123_000_000)), "1970-01-01T00:00:00.123+00:00");
    assert_eq!(wire::rfc3339_auto(&at(0, 456_789_000)), "1970-01-01T00:00:00.456789+00:00");
    assert_eq!(wire::rfc3339_auto(&at(0, 123_456_789)), "1970-01-01T00:00:00.123456789+00:00");
}

#[test]
fn serde_timestamp_matches_chrono_datetime_utc() {
    assert_eq!(serde_json::to_string(&S(Timestamp::from_millis(0).unwrap())).unwrap(), r#""1970-01-01T00:00:00Z""#);
    assert_eq!(serde_json::to_string(&S(at(0, 123_000_000))).unwrap(), r#""1970-01-01T00:00:00.123Z""#);
    assert_eq!(serde_json::to_string(&S(at(0, 456_789_000))).unwrap(), r#""1970-01-01T00:00:00.456789Z""#);
    assert_eq!(serde_json::to_string(&S(at(0, 123_456_789))).unwrap(), r#""1970-01-01T00:00:00.123456789Z""#);

    for text in [
        r#""1970-01-01T00:00:00Z""#,
        r#""1970-01-01T00:00:00.123Z""#,
        r#""1970-01-01T00:00:00.456789Z""#,
        r#""1970-01-01T00:00:00.123456789Z""#,
    ] {
        let parsed: S = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&parsed).unwrap(), text);
    }
}

#[test]
fn store_stamp_matches_chrono_seconds_and_micros_formats() {
    // Seconds when the stored instant has no fractional part, six digits otherwise.
    assert_eq!(wire::store_stamp(&at(0, 456_789_123)), "1970-01-01T00:00:00.456789+00:00");
    assert_eq!(wire::store_stamp(&at(0, 123_456_789)), "1970-01-01T00:00:00.123456+00:00");
    assert_eq!(wire::store_stamp(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
}

#[test]
fn zoned_stamp_matches_chrono_madrid_millis() {
    let summer = wire::parse_rfc3339("2026-06-15T12:00:00Z").unwrap();
    let winter = wire::parse_rfc3339("2026-12-15T12:00:00Z").unwrap();
    assert_eq!(wire::zoned_stamp(&summer, TimeZone::madrid()), "2026-06-15T14:00:00.000+02:00");
    assert_eq!(wire::zoned_stamp(&winter, TimeZone::madrid()), "2026-12-15T13:00:00.000+01:00");
}

#[test]
fn civil_display_matches_chrono_naive_formats() {
    let date = civil::Date::from_ymd_opt(2026, 12, 7).unwrap();
    assert_eq!(date.to_string(), "2026-12-07");
    let time = civil::Time::from_hms_opt(10, 36, 9).unwrap();
    assert_eq!(time.to_string(), "10:36");
    let dt = civil::DateTime::from_parts(date, time);
    assert_eq!(dt.to_string(), "2026-12-07T10:36:09");
}

#[test]
fn to_local_matches_chrono_tz_single() {
    let gap = local(2026, 3, 29, 2, 30, 0);
    assert!(matches!(TimeZone::madrid().instant_at(gap), LocalInstant::Gap(_)));
    let ambiguous = local(2026, 10, 25, 2, 30, 0);
    assert!(matches!(TimeZone::madrid().instant_at(ambiguous), LocalInstant::Fold(_)));
    let noon = local(2026, 6, 15, 12, 0, 0);
    assert_eq!(
        TimeZone::madrid().instant_at(noon),
        LocalInstant::Unique(wire::parse_rfc3339("2026-06-15T10:00:00Z").unwrap())
    );
    assert_eq!(
        TimeZone::canary().instant_at(noon),
        LocalInstant::Unique(wire::parse_rfc3339("2026-06-15T11:00:00Z").unwrap())
    );
}

#[test]
fn parse_rfc3339_matches_chrono() {
    assert_eq!(
        wire::parse_rfc3339("2026-06-15T14:00:00+02:00"),
        wire::parse_rfc3339("2026-06-15T12:00:00Z")
    );
    assert_eq!(
        wire::parse_rfc3339("1970-01-01T00:00:00.123456789Z").unwrap().to_string(),
        "1970-01-01T00:00:00.123456789Z"
    );
    // chrono truncates fractions past nine digits; jiff would reject them.
    assert_eq!(
        wire::parse_rfc3339("2026-10-30T12:00:00.1234567890+00:00").unwrap().to_string(),
        "2026-10-30T12:00:00.123456789Z"
    );
    // The legacy signed extended year this type serializes parses back.
    let legacy = wire::parse_rfc3339("-0001-01-01T00:00:00Z").unwrap();
    assert_eq!(legacy, "-0001-01-01T00:00:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(serde_json::from_str::<S>(r#""-0001-01-01T00:00:00Z""#).unwrap().0, legacy);
}

#[test]
fn parse_local_datetime_matches_chrono_forms() {
    let dt = wire::parse_local_datetime("2026-12-07T10:36:09.123").unwrap();
    assert_eq!(dt.to_string(), "2026-12-07T10:36:09");
    assert_eq!(dt.time().nanosecond(), 123_000_000);
    assert!(wire::parse_local_datetime("2026-12-07 10:36:09").is_some());
    let dt = wire::parse_local_datetime("2026-12-07T10:36").unwrap();
    assert_eq!(dt.time().second(), 0);
    assert_eq!(wire::parse_local_datetime("2026-12-07T10:36:09Z"), None);
    assert_eq!(wire::parse_local_datetime("2026-12-07"), wire::parse_date("2026-12-07").map(|d| civil::DateTime::from_parts(d, civil::Time::MIN)));
}

#[test]
fn parse_date_and_time_match_chrono_strictness() {
    assert!(wire::parse_date("2026-12-07").is_some());
    // chrono's `%Y-%m-%d` ignores padding, so legacy YAML can omit zeros.
    assert_eq!(wire::parse_date("2026-12-7"), civil::Date::from_ymd_opt(2026, 12, 7));
    assert_eq!(wire::parse_date("2026-12-07x"), None);
    assert_eq!(wire::parse_date("2026-12-07 "), None);
    assert!(wire::parse_time("10:36").is_some());
    assert_eq!(wire::parse_time("10:36:09"), None);
}

#[test]
fn signed_duration_matches_chrono() {
    assert_eq!(SignedDuration::microseconds(5_016_000).unwrap().num_microseconds(), Some(5_016_000));
    assert_eq!(SignedDuration::days(1).unwrap().num_seconds(), 86_400);
    let base = Timestamp::from_millis(0).unwrap();
    assert_eq!(base + SignedDuration::days(1).unwrap(), Timestamp::from_millis(86_400_000).unwrap());
    assert_eq!((base + SignedDuration::days(1).unwrap()) - base, SignedDuration::days(1).unwrap());
}

#[test]
fn millis_roundtrip_and_negative_epoch() {
    let ts = Timestamp::from_millis(1_793_361_600_000).unwrap();
    assert_eq!(ts.as_millis(), 1_793_361_600_000);
    let before_epoch = Timestamp::from_millis(-1).unwrap();
    assert_eq!(before_epoch.as_seconds(), -1);
    // chrono: -1 ms = -1 s + 999_000_000 ns (verified against chrono 0.4).
    assert_eq!(wire::store_stamp(&before_epoch), "1969-12-31T23:59:59.999000+00:00");
}

#[test]
fn pre_epoch_microseconds_match_chrono_floor() {
    // chrono: 1969-12-31T23:59:59.999999999Z -> 999999 µs fraction (floor).
    let ts = at(-1, 999_999_999);
    assert_eq!(wire::store_stamp(&ts), "1969-12-31T23:59:59.999999+00:00");
    // Exact microsecond values keep their existing results.
    assert_eq!(wire::parse_rfc3339("1969-12-31T23:59:59.999999Z"), wire::parse_store_stamp("1969-12-31T23:59:59.999999Z"));
    assert_eq!(
        wire::store_stamp(&wire::parse_rfc3339("1970-01-01T00:00:00.123456789Z").unwrap()),
        "1970-01-01T00:00:00.123456+00:00"
    );
}

#[test]
fn utc_conversion_is_fallible_at_the_timestamp_limit() {
    // jiff's UTC timestamp range ends before the civil range in year 9999.
    let late = local(9999, 12, 31, 23, 59, 59);
    assert_eq!(wire::timestamp_at_offset(late, 0), None);
    let early = local(9999, 1, 1, 0, 0, 0);
    assert!(wire::timestamp_at_offset(early, 0).is_some());
}

#[test]
fn timestamp_at_offset_is_fallible_at_the_timestamp_limit() {
    let late = local(9999, 12, 31, 3, 0, 0);
    // +02:00 pushes 03:00 past jiff's maximum timestamp (9999-12-30T22:00:00Z).
    assert_eq!(wire::timestamp_at_offset(late, 7_200), None);
    let ok = local(2026, 3, 29, 2, 30, 0);
    assert_eq!(
        wire::timestamp_at_offset(ok, 3_600),
        wire::parse_rfc3339("2026-03-29T01:30:00Z")
    );
}

#[test]
fn rfc3339_uses_legacy_extended_year_for_negative_years() {
    // chrono prints year -1 as `-0001`, not `-001`.
    let naive = local(-1, 1, 1, 0, 0, 0);
    let ts = wire::timestamp_at_offset(naive, 0).unwrap();
    assert_eq!(wire::rfc3339_auto(&ts), "-0001-01-01T00:00:00+00:00");
    assert_eq!(ts.to_string(), "-0001-01-01T00:00:00Z");
    assert_eq!(serde_json::to_string(&S(ts)).unwrap(), r#""-0001-01-01T00:00:00Z""#);
    // The serialized form restores the original timestamp through Serde.
    assert_eq!(serde_json::from_str::<S>(r#""-0001-01-01T00:00:00Z""#).unwrap(), S(ts));
    // Ordinary years keep the four-digit form.
    assert_eq!(wire::rfc3339_auto(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
}

#[test]
fn zoned_offsets_round_to_whole_minutes_like_chrono() {
    // Europe/Madrid's LMT offset -00:14:44 prints as -00:15, as chrono did.
    let lmt = wire::parse_rfc3339("1850-01-01T00:00:00Z").unwrap();
    assert!(wire::zoned_stamp(&lmt, TimeZone::madrid()).ends_with("-00:15"));
    // Contemporary whole-minute offsets are unchanged.
    let summer = wire::parse_rfc3339("2026-06-15T12:00:00Z").unwrap();
    assert!(wire::zoned_stamp(&summer, TimeZone::madrid()).ends_with("+02:00"));
}

#[test]
fn parsers_reject_leap_seconds_and_annotations() {
    // chrono rejected `:60`; jiff clamps it, so the boundary must not.
    assert_eq!(wire::parse_rfc3339("2016-12-31T23:59:60Z"), None);
    assert_eq!(wire::parse_rfc3339("2016-12-31T23:59:60+00:00"), None);
    assert_eq!(wire::parse_local_datetime("2016-12-31T23:59:60.5"), None);
    assert_eq!(wire::parse_local_datetime("2016-12-31 23:59:60"), None);
    assert!("2016-12-31T23:59:60Z".parse::<Timestamp>().is_err());
    // Ordinary `:59` timestamps stay valid.
    assert!(wire::parse_rfc3339("2016-12-31T23:59:59Z").is_some());
    // jiff's bracketed zone annotation is not part of strict RFC 3339.
    assert_eq!(wire::parse_rfc3339("2026-06-15T12:00:00Z[Europe/Madrid]"), None);
    assert!("2026-06-15T12:00:00Z[Europe/Madrid]".parse::<Timestamp>().is_err());
}

#[test]
fn local_fraction_longer_than_nine_digits_is_truncated() {
    // chrono read at most nine fractional digits and ignored the rest.
    let dt = wire::parse_local_datetime("2026-12-07T10:36:09.1234567890").unwrap();
    assert_eq!(dt.time().nanosecond(), 123_456_789);
    assert_eq!(wire::parse_local_datetime("2026-12-07T10:36:09."), None);
    assert_eq!(wire::parse_local_datetime("2026-12-07T10:36:09.1a2"), None);
}

#[test]
fn store_stamp_round_trips_the_stored_rows() {
    for text in [
        "2026-10-30T12:00:00+00:00",
        "2026-10-30T12:00:00.456789+00:00",
        "2026-10-30 12:00:00.456789",
        "2026-10-30",
    ] {
        let parsed = wire::parse_store_stamp(text).unwrap();
        assert!(wire::parse_store_stamp(&wire::store_stamp(&parsed)).is_some());
    }
    // A date alone is midnight UTC, as the Python line stored it.
    assert_eq!(
        wire::store_stamp(&wire::parse_store_stamp("2026-10-30").unwrap()),
        "2026-10-30T00:00:00+00:00"
    );
    // Years the Python line could not write are not stored timestamps.
    assert_eq!(wire::parse_store_stamp("10000-01-01T00:00:00Z"), None);
    assert_eq!(wire::parse_store_stamp("0000-12-31T23:59:59Z"), None);
}

#[test]
fn an_exported_stamp_keeps_its_own_offset_as_chrono_wrote_it() {
    assert_eq!(wire::normalize_rfc3339("2026-09-27T14:00:00+02:00").as_deref(), Some("2026-09-27T14:00:00+02:00"));
    assert_eq!(wire::normalize_rfc3339("2026-09-27T12:00:00Z").as_deref(), Some("2026-09-27T12:00:00+00:00"));
    assert_eq!(wire::normalize_rfc3339("2026-09-27T14:00:00.5-03:30").as_deref(), Some("2026-09-27T14:00:00.500000-03:30"));
    assert_eq!(wire::normalize_rfc3339("2026-09-27T14:00:00.000000+01:00").as_deref(), Some("2026-09-27T14:00:00+01:00"));
    assert_eq!(wire::normalize_rfc3339("10000-01-01T00:00:00Z"), None);
    assert_eq!(wire::normalize_rfc3339("2026-09-27 14:00:00"), None);
}

#[test]
fn a_stored_stamp_drops_digits_past_a_microsecond() {
    let parsed = wire::parse_store_stamp("2026-10-30T12:00:00.123456789+00:00").expect("nanoseconds are read");
    assert_eq!(wire::store_stamp(&parsed), "2026-10-30T12:00:00.123456+00:00");
    let before_epoch = wire::parse_store_stamp("1969-12-31T23:59:59.999999999+00:00").expect("before the epoch too");
    assert_eq!(wire::store_stamp(&before_epoch), "1969-12-31T23:59:59.999999+00:00");
}
