//! Permanent compatibility test for the `jiff` time shim: every expected
//! string below is the exact `chrono`/`chrono-tz` wire format recorded before
//! the migration (see the removed `tests/golden_record.rs`). No `chrono` is
//! linked here — only hardcoded golden literals.
use ceh_core::time::{
    self, SignedDuration, Timestamp, civil,
};
use serde::{Deserialize, Serialize};

/// Helper mirroring `chrono::DateTime<Utc>`'s serde: an RFC 3339 string with
/// an AutoSi fraction and a `Z` suffix.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct S(Timestamp);

fn at(secs: i64, nanos: u32) -> Timestamp {
    let date = time::rfc3339_secs(&Timestamp::from_millis(secs * 1_000).unwrap());
    let date = date.strip_suffix("+00:00").unwrap();
    let fraction = if nanos == 0 {
        String::new()
    } else {
        format!(".{nanos:09}")
    };
    time::parse_rfc3339(&format!("{date}{fraction}Z")).unwrap_or_else(|| panic!("bad epoch {secs}"))
}

#[test]
fn rfc3339_auto_matches_chrono_to_rfc3339() {
    assert_eq!(time::rfc3339_auto(&Timestamp::from_millis(0).unwrap()), "1970-01-01T00:00:00+00:00");
    assert_eq!(time::rfc3339_auto(&at(0, 123_000_000)), "1970-01-01T00:00:00.123+00:00");
    assert_eq!(time::rfc3339_auto(&at(0, 456_789_000)), "1970-01-01T00:00:00.456789+00:00");
    assert_eq!(time::rfc3339_auto(&at(0, 123_456_789)), "1970-01-01T00:00:00.123456789+00:00");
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
fn rfc3339_opts_match_chrono_seconds_format() {
    assert_eq!(time::rfc3339_micros_z(&at(0, 456_789_123)), "1970-01-01T00:00:00.456789Z");
    assert_eq!(time::rfc3339_secs(&at(0, 123_456_789)), "1970-01-01T00:00:00+00:00");
    assert_eq!(time::rfc3339_micros(&at(0, 123_456_789)), "1970-01-01T00:00:00.123456+00:00");
}

#[test]
fn rfc3339_millis_offset_matches_chrono_madrid() {
    let summer = time::parse_rfc3339("2026-06-15T12:00:00Z").unwrap();
    let winter = time::parse_rfc3339("2026-12-15T12:00:00Z").unwrap();
    assert_eq!(
        time::rfc3339_millis_offset(&summer, time::TimeZone::madrid()),
        "2026-06-15T14:00:00.000+02:00"
    );
    assert_eq!(
        time::rfc3339_millis_offset(&winter, time::TimeZone::madrid()),
        "2026-12-15T13:00:00.000+01:00"
    );
}

#[test]
fn civil_display_matches_chrono_naive_formats() {
    let date = civil::Date::from_ymd_opt(2026, 12, 7).unwrap();
    assert_eq!(date.to_string(), "2026-12-07");
    let time = civil::Time::from_hms_opt(10, 36, 9).unwrap();
    assert_eq!(time.to_string(), "10:36");
    let dt = date.and_time(time);
    assert_eq!(dt.to_string(), "2026-12-07T10:36:09");
}

#[test]
fn to_local_matches_chrono_tz_single() {
    let gap = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
    assert_eq!(time::TimeZone::madrid().to_local(gap), None);
    let ambiguous = civil::DateTime::from_ymd_hms_opt(2026, 10, 25, 2, 30, 0).unwrap();
    assert_eq!(time::TimeZone::madrid().to_local(ambiguous), None);
    let noon = civil::DateTime::from_ymd_hms_opt(2026, 6, 15, 12, 0, 0).unwrap();
    assert_eq!(
        time::TimeZone::madrid().to_local(noon),
        time::parse_rfc3339("2026-06-15T10:00:00Z")
    );
    assert_eq!(
        time::TimeZone::canary().to_local(noon),
        time::parse_rfc3339("2026-06-15T11:00:00Z")
    );
}

#[test]
fn parse_rfc3339_matches_chrono() {
    assert_eq!(
        time::parse_rfc3339("2026-06-15T14:00:00+02:00"),
        time::parse_rfc3339("2026-06-15T12:00:00Z")
    );
    assert_eq!(time::parse_rfc3339("1970-01-01T00:00:00.123456789Z").unwrap().subsec_nanos(), 123_456_789);
    // chrono truncates fractions past nine digits; jiff would reject them.
    assert_eq!(
        time::parse_rfc3339("2026-10-30T12:00:00.1234567890+00:00").unwrap().subsec_nanos(),
        123_456_789
    );
    // The legacy signed extended year this type serializes parses back.
    let legacy = time::parse_rfc3339("-0001-01-01T00:00:00Z").unwrap();
    assert_eq!(legacy, "-0001-01-01T00:00:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(serde_json::from_str::<S>(r#""-0001-01-01T00:00:00Z""#).unwrap().0, legacy);
}

#[test]
fn parse_naive_datetime_matches_chrono_strictness() {
    let dt = time::parse_naive_datetime("2026-12-07T10:36:09.123", "%Y-%m-%dT%H:%M:%S%.f").unwrap();
    assert_eq!(dt.nanosecond(), 123_000_000);
    assert_eq!(dt.to_string(), "2026-12-07T10:36:09");
    assert!(time::parse_naive_datetime("2026-12-07 10:36:09", "%Y-%m-%d %H:%M:%S%.f").is_some());
    let dt = time::parse_naive_datetime("2026-12-07T10:36", "%Y-%m-%dT%H:%M").unwrap();
    assert_eq!(dt.second(), 0);
    // chrono rejects trailing input: "%Y-%m-%dT%H:%M" cannot parse "…T10:36:09".
    assert_eq!(time::parse_naive_datetime("2026-12-07T10:36:09", "%Y-%m-%dT%H:%M"), None);
}

#[test]
fn parse_naive_date_and_time_match_chrono_strictness() {
    assert!(time::parse_naive_date("2026-12-07", "%Y-%m-%d").is_some());
    // chrono's `%Y-%m-%d` ignores padding, so legacy YAML can omit zeros.
    assert_eq!(
        time::parse_naive_date("2026-12-7", "%Y-%m-%d"),
        civil::Date::from_ymd_opt(2026, 12, 7)
    );
    assert_eq!(time::parse_naive_date("2026-12-07x", "%Y-%m-%d"), None);
    assert_eq!(time::parse_naive_date("2026-12-07 ", "%Y-%m-%d"), None);
    assert!(time::parse_naive_time("10:36", "%H:%M").is_some());
    assert_eq!(time::parse_naive_time("10:36:09", "%H:%M"), None);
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
    assert_eq!(before_epoch.subsec_nanos(), 999_000_000);
}

#[test]
fn pre_epoch_microseconds_match_chrono_floor() {
    // chrono: 1969-12-31T23:59:59.999999999Z -> -1 µs (floor), 999_999 µs fraction.
    let ts = at(-1, 999_999_999);
    assert_eq!(ts.as_micros(), -1);
    assert_eq!(ts.subsec_micros(), 999_999);
    // Exact microsecond values keep their existing results.
    let exact = Timestamp::from_micros(-1_000_000).unwrap();
    assert_eq!(exact.as_micros(), -1_000_000);
    assert_eq!(exact.subsec_micros(), 0);
    assert_eq!(at(0, 123_456_789).as_micros(), 123_456);
}

#[test]
fn from_utc_is_fallible_at_the_timestamp_limit() {
    // jiff's UTC timestamp range ends before the civil range in year 9999.
    let late = civil::DateTime::from_ymd_hms_opt(9999, 12, 31, 23, 59, 59).unwrap();
    assert_eq!(Timestamp::from_utc(late), None);
    let early = civil::DateTime::from_ymd_hms_opt(9999, 1, 1, 0, 0, 0).unwrap();
    assert!(Timestamp::from_utc(early).is_some());
}

#[test]
fn timestamp_from_offset_is_fallible_at_the_timestamp_limit() {
    let late = civil::DateTime::from_ymd_hms_opt(9999, 12, 31, 3, 0, 0).unwrap();
    // +02:00 pushes 03:00 past jiff's maximum timestamp (9999-12-30T22:00:00Z).
    assert_eq!(time::timestamp_from_offset(late, 7_200), None);
    let ok = civil::DateTime::from_ymd_hms_opt(2026, 3, 29, 2, 30, 0).unwrap();
    assert_eq!(
        time::timestamp_from_offset(ok, 3_600),
        time::parse_rfc3339("2026-03-29T01:30:00Z")
    );
}

#[test]
fn rfc3339_uses_legacy_extended_year_for_negative_years() {
    // chrono prints year -1 as `-0001`, not `-001`.
    let naive = civil::DateTime::from_ymd_hms_opt(-1, 1, 1, 0, 0, 0).unwrap();
    let ts = Timestamp::from_utc(naive).unwrap();
    assert_eq!(time::rfc3339_auto(&ts), "-0001-01-01T00:00:00+00:00");
    assert_eq!(ts.to_string(), "-0001-01-01T00:00:00Z");
    assert_eq!(serde_json::to_string(&S(ts)).unwrap(), r#""-0001-01-01T00:00:00Z""#);
    // The serialized form restores the original timestamp through Serde.
    assert_eq!(
        serde_json::from_str::<S>(r#""-0001-01-01T00:00:00Z""#).unwrap(),
        S(ts)
    );
    // Ordinary years keep the four-digit form.
    assert_eq!(
        time::rfc3339_auto(&Timestamp::from_millis(0).unwrap()),
        "1970-01-01T00:00:00+00:00"
    );
}

#[test]
fn offset_string_rounds_to_nearest_minute_like_chrono() {
    // Europe/Madrid's LMT offset -00:14:44 prints as -00:15, as chrono did.
    assert_eq!(time::offset_string(-884), "-00:15");
    assert_eq!(time::offset_string(884), "+00:15");
    // Contemporary whole-minute offsets are unchanged.
    assert_eq!(time::offset_string(7_200), "+02:00");
    assert_eq!(time::offset_string(-3_600), "-01:00");
    assert_eq!(time::offset_string(0), "+00:00");
}

#[test]
fn statistics_parsers_reject_leap_seconds_and_annotations() {
    // chrono rejected `:60`; jiff clamps it, so the boundary must not.
    assert_eq!(time::parse_rfc3339("2016-12-31T23:59:60Z"), None);
    assert_eq!(time::parse_rfc3339("2016-12-31T23:59:60+00:00"), None);
    assert_eq!(
        time::parse_naive_datetime("2016-12-31T23:59:60.5", "%Y-%m-%dT%H:%M:%S%.f"),
        None
    );
    assert_eq!(
        time::parse_naive_datetime("2016-12-31 23:59:60", "%Y-%m-%d %H:%M:%S%.f"),
        None
    );
    assert!("2016-12-31T23:59:60Z".parse::<Timestamp>().is_err());
    // Ordinary `:59` timestamps stay valid.
    assert!(time::parse_rfc3339("2016-12-31T23:59:59Z").is_some());
    // jiff's bracketed zone annotation is not part of strict RFC 3339.
    assert_eq!(time::parse_rfc3339("2026-06-15T12:00:00Z[Europe/Madrid]"), None);
    assert!("2026-06-15T12:00:00Z[Europe/Madrid]".parse::<Timestamp>().is_err());
}

#[test]
fn naive_fraction_longer_than_nine_digits_is_truncated() {
    // chrono read at most nine fractional digits and ignored the rest.
    let dt =
        time::parse_naive_datetime("2026-12-07T10:36:09.1234567890", "%Y-%m-%dT%H:%M:%S%.f")
            .unwrap();
    assert_eq!(dt.nanosecond(), 123_456_789);
    assert_eq!(
        time::parse_naive_datetime("2026-12-07T10:36:09.", "%Y-%m-%dT%H:%M:%S%.f"),
        None
    );
    assert_eq!(
        time::parse_naive_datetime("2026-12-07T10:36:09.1a2", "%Y-%m-%dT%H:%M:%S%.f"),
        None
    );
}
