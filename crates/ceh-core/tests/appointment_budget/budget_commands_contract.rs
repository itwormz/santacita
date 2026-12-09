use ceh_core::wire;
use ceh_core::appointment_budget::{AppointmentBudget, AppointmentPolicy, BudgetError, TargetSource};
use ceh_core::budget_commands::{BudgetCommand, apply_budget_command};
use ceh_core::time::{SignedDuration, Timestamp};

fn utc(text: &str) -> Timestamp {
    wire::parse_rfc3339(text).expect("RFC 3339")
}

fn minutes(value: i64) -> SignedDuration {
    SignedDuration::seconds(value * 60).expect("minutes in range")
}

#[test]
fn apply_policy_switching_adaptive_off_clears_manual_target() {
    let mut policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let now = utc("2026-11-03T11:00:00Z");
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::SetDailyTarget(Some(20)), now).unwrap();
    assert_eq!(budget.summary(now, &policy, false).target_source, TargetSource::Manual);
    let next = AppointmentPolicy { adaptive_target: false, daily_target: 8, ..policy.clone() };
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::ApplyPolicy(next), now).unwrap();
    let summary = budget.summary(now, &policy, false);
    assert_eq!((summary.manual_target, summary.target, summary.target_source), (None, 8, TargetSource::Base));
}

#[test]
fn apply_policy_keeping_adaptive_preserves_manual_target() {
    let mut policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let now = utc("2026-11-03T11:00:00Z");
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::SetDailyTarget(Some(20)), now).unwrap();
    let next = AppointmentPolicy { daily_target: 9, ..policy.clone() };
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::ApplyPolicy(next), now).unwrap();
    assert_eq!(budget.summary(now, &policy, false).target, 20);
}

#[test]
fn a_cod_oper_answer_is_recorded_for_statistics_but_adds_no_pause() {
    // Owner decision (2026-11-11): the extra pauses after `cod. oper` are gone. The answer still counts and
    // still marks a possible restriction; only the ordinary minimum pause between attempts applies.
    let policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let start = utc("2026-11-03T11:00:00Z");
    budget.submitted(start, &policy);
    budget.cod_oper(start + minutes(1), &policy);
    assert!(budget.restricted(), "the possible restriction stays visible");
    assert_eq!(budget.restriction_until(), None, "no pause is scheduled");
    let summary = budget.summary(start + minutes(2), &policy, false);
    assert_eq!(summary.cod_oper_count, 1);
    assert!(summary.restricted);
    assert_ne!(summary.wait_reason, Some(ceh_core::appointment_budget::WaitReason::CodOper));
    assert_eq!(budget.next_submission(start + minutes(2), &policy, false), start + minutes(15));
    // A further attempt does not start a longer pause either.
    budget.submitted(start + minutes(15), &policy);
    assert_eq!(budget.restriction_until(), None);
    assert_eq!(budget.next_submission(start + minutes(16), &policy, false), start + minutes(30));
}

#[test]
fn apply_policy_changing_distribution_resets_todays_choice() {
    let mut policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let now = utc("2026-11-03T11:00:00Z");
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::SetDistribution { disabled: true }, now).unwrap();
    assert!(!budget.distributes(&policy));
    let next = AppointmentPolicy { distribute_attempts: true, ..policy.clone() };
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::ApplyPolicy(next), now).unwrap();
    assert!(budget.distributes(&policy), "profile choice replaces the temporary disable");
}

#[test]
fn set_daily_target_invalid_is_rejected_without_change() {
    let mut policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let now = utc("2026-11-03T11:00:00Z");
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::SetDailyTarget(Some(20)), now).unwrap();
    for bad in [0, i32::MAX as u32 + 1] {
        assert_eq!(
            apply_budget_command(&mut budget, &mut policy, BudgetCommand::SetDailyTarget(Some(bad)), now),
            Err(BudgetError::InvalidTarget)
        );
    }
    assert_eq!(budget.summary(now, &policy, false).manual_target, Some(20));
}

#[test]
fn try_now_command_allows_an_immediate_attempt_keeping_minimum_pause() {
    let mut policy = AppointmentPolicy::default();
    let mut budget = AppointmentBudget::default();
    let start = utc("2026-11-03T11:00:00Z");
    budget.submitted(start, &policy);
    budget.cod_oper(start + minutes(1), &policy);
    apply_budget_command(&mut budget, &mut policy, BudgetCommand::TryNow, start + minutes(2)).unwrap();
    assert_eq!(budget.next_submission(start + minutes(2), &policy, false), start + minutes(15));
}

#[test]
fn binding_a_copied_document_keeps_todays_manual_target_and_distribution_choice() {
    let policy = AppointmentPolicy::default();
    let now = utc("2026-11-03T11:00:00Z");
    let mut before = AppointmentBudget::default();
    before.set_daily_target(Some(12), now, &policy).unwrap();
    before.set_distribution(false, now, &policy);
    // The document's own saved budget has real usage but none of today's explicit choices.
    let mut bound = AppointmentBudget::default();
    bound.submitted(now - SignedDuration::hours(1).expect("hour in range"), &policy);
    bound.carry_today_choices_from(&before, now, &policy);
    let summary = bound.summary(now, &policy, false);
    assert_eq!((summary.sent, summary.manual_target, summary.disabled), (1, Some(12), false));
}

#[test]
fn choices_from_another_day_are_not_carried_to_a_bound_document() {
    let policy = AppointmentPolicy::default();
    let yesterday = utc("2026-11-02T11:00:00Z");
    let now = utc("2026-11-03T11:00:00Z");
    let mut before = AppointmentBudget::default();
    before.set_daily_target(Some(12), yesterday, &policy).unwrap();
    let mut bound = AppointmentBudget::default();
    bound.carry_today_choices_from(&before, now, &policy);
    assert_eq!(bound.summary(now, &policy, false).manual_target, None);
}

#[test]
fn without_a_minimum_pause_the_next_attempt_is_never_held_back_by_the_previous_one() {
    let policy = AppointmentPolicy::default().without_minimum_pause();
    assert_eq!(policy.minimum_pause_minutes, 0);
    assert!(policy.is_valid(), "a policy without the pause is complete");
    let mut budget = AppointmentBudget::default();
    let start = utc("2026-11-03T11:00:00Z");
    budget.submitted(start, &policy);
    let soon = start + SignedDuration::seconds(10).expect("seconds in range");
    assert_eq!(budget.next_submission(soon, &policy, false), soon);
    assert_eq!(budget.summary(soon, &policy, false).wait_reason, None);
    // Python's own default is unchanged, so the recorded Python scenarios still replay.
    assert_eq!(AppointmentPolicy::default().minimum_pause_minutes, 15);
}

#[test]
fn a_planned_day_never_goes_past_ten_attempts_or_outside_its_plan() {
    use ceh_core::appointment_budget::{AppointmentBudget, AppointmentPolicy, WaitReason};
    let utc = |text: &str| ceh_core::wire::parse_rfc3339(text).unwrap();
    let policy = AppointmentPolicy { daily_target: 50, hot_moments: "09:00".into(), ..Default::default() }
        .planned_day()
        .without_minimum_pause();
    assert!(policy.is_valid());
    assert_eq!((policy.daily_target, policy.working_hours.as_str()), (10, "08:00-20:00"));
    let mut budget = AppointmentBudget::default();
    // 07:00 in Madrid: even the first attempt waits for the plan (the first ordinary one near 08:40, or 09:00:30).
    let early = utc("2026-12-10T06:00:00Z");
    let first = budget.next_submission(early, &policy, false);
    assert!(first >= utc("2026-12-10T07:00:00Z") && first <= utc("2026-12-10T08:00:30Z"), "{first:?}");
    // A manual target for today above ten is still ten.
    budget.set_daily_target(Some(20), early, &policy).unwrap();
    assert_eq!(budget.target(&policy), 10);
    // The quick retry after an office does not jump the plan.
    assert_eq!(budget.next_submission(early, &policy, true), first);
    let noon = utc("2026-12-10T11:00:00Z");
    for _ in 0..10 {
        budget.submitted(noon, &policy);
    }
    assert_eq!(budget.next_submission(noon, &policy, false), utc("2026-12-11T07:00:00Z"));
    assert_eq!(budget.summary(noon, &policy, false).wait_reason, Some(WaitReason::DayDone));
    // A policy with bad hours or more hot moments than attempts for them is invalid.
    let bad = AppointmentPolicy { working_hours: "20:00-08:00".into(), ..Default::default() };
    assert!(!bad.is_valid());
    let crowded = AppointmentPolicy { daily_target: 4, hot_moments: "09:00 10:00 11:00".into(), ..Default::default() }.planned_day();
    assert!(!crowded.is_valid());
}

#[test]
fn a_planned_days_first_attempt_goes_at_once_inside_the_working_hours() {
    let utc = |text: &str| ceh_core::wire::parse_rfc3339(text).unwrap();
    let policy = AppointmentPolicy::default().planned_day().without_minimum_pause();
    let mut budget = AppointmentBudget::default();
    // 18:01 in Madrid: nothing sent today, so the pass starts now instead of waiting for a planned spot.
    let start = utc("2026-12-09T17:01:00Z");
    assert_eq!(budget.next_submission(start, &policy, false), start);
    // After it, the next one waits for the plan.
    budget.submitted(start, &policy);
    assert!(budget.next_submission(start, &policy, false) > start);
    // 21:00 in Madrid: outside the hours even the first one waits for tomorrow's start.
    let late = utc("2026-12-10T20:00:00Z");
    let mut fresh = AppointmentBudget::default();
    assert_eq!(fresh.next_submission(late, &policy, false), utc("2026-12-11T07:00:00Z"));
}
