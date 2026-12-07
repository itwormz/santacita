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
    assert_eq!(time::parse_naive_date("2026-12-7", "%Y-%m-%d"), None);
    assert_eq!(time::parse_naive_date("2026-12-07x", "%Y-%m-%d"), None);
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
