use ceh_core::wire;
use ceh_core::appointment_schedule::{attempt_windows, earliest_submission};
use ceh_core::time::{SignedDuration, Timestamp};

fn utc(text: &str) -> Timestamp {
    wire::parse_rfc3339(text).expect("RFC 3339")
}

fn minutes(value: i64) -> SignedDuration {
    SignedDuration::seconds(value * 60).expect("minutes in range")
}

#[test]
fn daytime_and_evening_windows_follow_madrid_clock() {
    let morning = utc("2026-11-04T06:00:00Z");
    let windows = attempt_windows(morning, 3).unwrap();
    assert_eq!(
        windows[0],
        (utc("2026-11-04T10:30:00Z"), utc("2026-11-04T11:30:00Z"))
    );
    assert_eq!(windows[2].1, utc("2026-11-04T17:30:00Z"));
    let evening = utc("2026-07-04T17:00:00Z");
    assert_eq!(
        attempt_windows(evening, 1).unwrap(),
        vec![(utc("2026-07-04T21:30:00Z"), utc("2026-07-04T22:00:00Z"))]
    );
    assert!(attempt_windows(evening, 0).unwrap().is_empty());
}

#[test]
fn takes_the_later_of_minimum_interval_and_restriction() {
    let now = utc("2026-11-04T11:00:00Z");
    let restriction = now + minutes(30);
    assert_eq!(
        earliest_submission(Some(now), Some(restriction), minutes(15)),
        Some(restriction)
    );
    assert_eq!(
        earliest_submission(Some(now), None, minutes(15)),
        Some(now + minutes(15))
    );
}

#[test]
fn cod_oper_adds_no_cooldown_but_the_adaptive_target_still_crosses_madrid_midnight() {
    // Python 0.3.x paused 30/60 minutes after `cod. oper`; that pause is gone by owner decision (2026-11-11).
    // The answer is still recorded, and the next day's estimate still drops by one.
    use ceh_core::appointment_budget::{AppointmentBudget, AppointmentPolicy};
    let policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let now = utc("2026-11-04T22:40:00Z");
    budget.submitted(now, &policy);
    budget.submitted(now + minutes(1), &policy);
    budget.cod_oper(now + minutes(2), &policy);
    let tomorrow = utc("2026-11-04T23:00:00Z");
    // Only the ordinary 15-minute pause (long over by midnight) applies.
    assert_eq!(budget.next_submission(tomorrow, &policy, true), tomorrow);
    // Python 0.3.x never estimates fewer than five attempts for the next day.
    assert_eq!(budget.target(&policy), 5);
    assert_eq!(budget.remaining(&policy), 5);
    let submitted = tomorrow;
    budget.submitted(submitted, &policy);
    assert_eq!(budget.next_submission(submitted, &policy, true), submitted + minutes(15));
    budget.ordinary_result(submitted);
    assert_eq!(budget.next_submission(submitted, &policy, true), submitted + minutes(15));
}

#[test]
fn huge_target_returns_bounded_windows_quickly() {
    let started = std::time::Instant::now();
    let windows = attempt_windows(utc("2026-11-04T08:00:00Z"), u32::MAX).unwrap();
    assert!(!windows.is_empty() && windows.len() <= 24 * 60);
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
}

fn seconds(value: i64) -> SignedDuration {
    SignedDuration::seconds(value).expect("seconds in range")
}

#[test]
fn a_planned_day_reads_working_hours_and_hot_moments() {
    use ceh_core::appointment_schedule::DayPlan;
    let plan = DayPlan::parse("08:00-20:00", "14:00 09:00,09:00").unwrap();
    assert_eq!((plan.from, plan.until, plan.hot), (480, 1200, vec![540, 840]));
    assert!(DayPlan::parse("08:00-24:00", "").is_some());
    for (hours, hot) in [("20:00-08:00", ""), ("8:00-20:00", ""), ("08:00-20:00", "24:00"), ("08:00-20:00", "9:00"), ("08:60-20:00", "")] {
        assert!(DayPlan::parse(hours, hot).is_none(), "{hours} / {hot}");
    }
}

#[test]
fn a_planned_day_puts_two_attempts_after_each_hot_moment_and_spreads_the_rest_over_working_hours() {
    use ceh_core::appointment_schedule::{DayPlan, planned_windows};
    let plan = DayPlan::parse("08:00-20:00", "09:00 14:00").unwrap();
    // 07:00 in Madrid (UTC+1 in December), ten attempts left.
    let windows = planned_windows(utc("2026-12-10T06:00:00Z"), 10, &plan).unwrap();
    assert_eq!(windows.len(), 10);
    assert!(windows.windows(2).all(|pair| pair[0].0 <= pair[1].0), "earliest first");
    for hot in ["2026-12-10T08:00:30Z", "2026-12-10T08:02:30Z", "2026-12-10T13:00:30Z", "2026-12-10T13:02:30Z"] {
        assert!(windows.contains(&(utc(hot), utc(hot) + seconds(60))), "{hot}");
    }
    // The six others: evenly over 08:00–20:00 (centres 09:00, 11:00, … 19:00), each within ten minutes.
    for centre in ["2026-12-10T08:00:00Z", "2026-12-10T10:00:00Z", "2026-12-10T12:00:00Z", "2026-12-10T14:00:00Z", "2026-12-10T16:00:00Z", "2026-12-10T18:00:00Z"] {
        let centre = utc(centre);
        assert!(
            windows.iter().any(|(start, end)| *end - *start == minutes(10) && (*start - centre).abs() <= minutes(10)),
            "{centre:?}"
        );
    }
    assert_eq!(planned_windows(utc("2026-12-10T06:00:00Z"), 10, &plan), Some(windows), "the same plan all day");
}

#[test]
fn a_planned_day_started_late_keeps_only_what_is_still_ahead() {
    use ceh_core::appointment_schedule::{DayPlan, next_working_start, planned_windows};
    let plan = DayPlan::parse("08:00-20:00", "09:00 14:00").unwrap();
    // 13:01 in Madrid, three attempts left: 09:00 is gone, both 14:00 attempts and one ordinary one remain.
    let windows = planned_windows(utc("2026-12-10T12:01:00Z"), 3, &plan).unwrap();
    assert_eq!(windows.len(), 3);
    assert_eq!(windows[0].0, utc("2026-12-10T13:00:30Z"));
    assert_eq!(windows[1].0, utc("2026-12-10T13:02:30Z"));
    assert!((windows[2].0 - utc("2026-12-10T15:30:30Z")).abs() <= minutes(10));
    // Only one left: the hot moment takes it first.
    assert_eq!(planned_windows(utc("2026-12-10T12:01:00Z"), 1, &plan).unwrap()[0].0, utc("2026-12-10T13:00:30Z"));
    // After the working hours and the last hot moment nothing is left today; tomorrow starts at 08:00.
    assert!(planned_windows(utc("2026-12-10T19:30:00Z"), 5, &plan).unwrap().is_empty());
    assert!(planned_windows(utc("2026-12-10T06:00:00Z"), 0, &plan).unwrap().is_empty());
    assert_eq!(next_working_start(utc("2026-12-10T19:30:00Z"), &plan), Some(utc("2026-12-11T07:00:00Z")));
}

#[test]
fn a_planned_day_started_near_closing_does_not_crowd_its_attempts() {
    use ceh_core::appointment_schedule::{DayPlan, planned_windows};
    let plan = DayPlan::parse("08:00-20:00", "").unwrap();
    // 19:50 in Madrid: ten minutes left, less than the spacing, so nothing more today.
    assert!(planned_windows(utc("2026-12-10T18:50:00Z"), 9, &plan).unwrap().is_empty());
    // 19:00: one hour fits three attempts at twenty minutes, and none ends after 20:00.
    let windows = planned_windows(utc("2026-12-10T18:00:00Z"), 9, &plan).unwrap();
    assert_eq!(windows.len(), 3);
    assert!(windows.iter().all(|(_, end)| *end <= utc("2026-12-10T19:00:00Z")));
    assert!(windows.windows(2).all(|pair| pair[1].0 - pair[0].0 >= minutes(10)));
}

#[test]
fn a_key_moment_in_the_skipped_spring_hour_keeps_the_days_plan() {
    use ceh_core::appointment_schedule::{DayPlan, planned_windows};
    // 28 March 2027: Madrid skips 02:00-03:00. A moment at 02:30 is read as 03:30 and the rest of the plan stays.
    let plan = DayPlan::parse("08:00-20:00", "02:30").unwrap();
    let windows = planned_windows(utc("2027-03-27T23:30:00Z"), 10, &plan).unwrap();
    assert_eq!(windows.len(), 10);
    assert_eq!(windows[0].0, utc("2027-03-28T01:30:30Z"));
}

