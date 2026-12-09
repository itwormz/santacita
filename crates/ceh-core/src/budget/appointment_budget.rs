//! Per-profile daily appointment budget. The browser adapter supplies observations
//! and submission receipts; this state does not interact with the browser.
//! Behaviour follows Python 0.3.6 (`app/appointment_budget.py`).
use crate::appointment_schedule::{
    DayPlan, PLANNED_DAY_CAP, attempt_windows, earliest_submission, next_working_start, planned_windows,
    within_working_hours,
};
use crate::model::PageKind;
use crate::time::{SignedDuration, Timestamp, civil};

/// Adaptive estimates never drop below this many attempts.
const ADAPTIVE_FLOOR: u32 = 5;
const MAX_MANUAL_TARGET: u32 = i32::MAX as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicantAfterBanner {
    Restart,
    Reload,
    Fill,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct AppointmentPolicy {
    pub confirm_new_round: bool,
    pub applicant_after_banner: Option<ApplicantAfterBanner>,
    pub applicant_banner_delay_seconds: u32,
    pub daily_target: u32,
    pub adaptive_target: bool,
    pub distribute_attempts: bool,
    pub retry_after_office: bool,
    pub minimum_pause_minutes: u32,
    /// `HH:MM-HH:MM` (Madrid): set, it makes the day planned — attempts only by plan, never more than ten, none
    /// outside the plan. Empty for the fingerprint and regreso flows, whose behaviour does not change.
    pub working_hours: String,
    /// `HH:MM` moments separated by spaces; each takes two attempts of a planned day.
    pub hot_moments: String,
}

impl Default for AppointmentPolicy {
    fn default() -> Self {
        Self {
            confirm_new_round: true,
            applicant_after_banner: None,
            applicant_banner_delay_seconds: 5,
            daily_target: 10,
            adaptive_target: true,
            distribute_attempts: false,
            retry_after_office: true,
            minimum_pause_minutes: 15,
            working_hours: String::new(),
            hot_moments: String::new(),
        }
    }
}

impl AppointmentPolicy {
    /// The policy the application runs with: no minimum pause between attempts (owner decision, 2026-11-11). The field
    /// stays in the model so Python's recorded scenarios, which use its 15-minute default, still replay unchanged.
    pub fn without_minimum_pause(mut self) -> Self {
        self.minimum_pause_minutes = 0;
        self
    }
    pub fn is_valid(&self) -> bool {
        // The minimum pause is not a setting any more (see `without_minimum_pause`), so it is not checked.
        let planned = self.working_hours.is_empty() && self.hot_moments.is_empty()
            || self.day_plan().is_some_and(|plan| {
                self.daily_target <= PLANNED_DAY_CAP && plan.hot.len() as u32 * 2 <= self.daily_target
            });
        self.daily_target > 0 && (1..=3600).contains(&self.applicant_banner_delay_seconds) && planned
    }
    /// The planned day, when the policy has working hours.
    pub fn day_plan(&self) -> Option<DayPlan> {
        (!self.working_hours.is_empty()).then(|| DayPlan::parse(&self.working_hours, &self.hot_moments)).flatten()
    }
    /// The policy of a Recogida de TIE profile: a planned day (08:00–20:00 unless set), at most ten attempts,
    /// no adaptive estimate.
    pub fn planned_day(mut self) -> Self {
        if self.working_hours.is_empty() {
            self.working_hours = "08:00-20:00".to_owned();
        }
        self.daily_target = self.daily_target.min(PLANNED_DAY_CAP);
        self.adaptive_target = false;
        self.distribute_attempts = true;
        self
    }
    /// The policy of any other service: no planned day, even when the profile was a Recogida one before.
    pub fn unplanned(mut self) -> Self {
        self.working_hours.clear();
        self.hot_moments.clear();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BudgetError {
    /// A manual daily target must be an integer from 1 to 2 147 483 647.
    InvalidTarget,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct RestrictionOffice {
    pub at: Timestamp,
    pub names: Vec<String>,
    pub result: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct RestrictionEpisode {
    pub first: Timestamp,
    pub last: Timestamp,
    pub recovered: Timestamp,
    pub offices: Vec<RestrictionOffice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    Window,
    /// A planned day has no attempts left: the search waits for the next day's working hours.
    DayDone,
    MinimumPause,
    CodOper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSource {
    Manual,
    Adaptive,
    Base,
}

/// Same keys and meaning as Python 0.3.6 `AppointmentBudget.summary()`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BudgetSummary {
    pub wait_reason: Option<WaitReason>,
    pub attempt_window: Option<(Timestamp, Timestamp)>,
    pub target_source: TargetSource,
    pub manual_target: Option<u32>,
    pub adaptive_enabled: bool,
    pub adaptive_target: Option<u32>,
    pub base_target: u32,
    pub target: u32,
    pub sent: u32,
    pub remaining: u32,
    pub disabled: bool,
    pub banners: u32,
    pub no_slots: u32,
    pub immediate_attempt: bool,
    pub cod_oper_count: u32,
    pub ready: Timestamp,
    pub restricted: bool,
    pub offices: u32,
    pub next_target: Option<u32>,
    pub episode_history: Vec<RestrictionEpisode>,
    pub episode_offices: Vec<RestrictionOffice>,
    pub first_cod_oper: Option<Timestamp>,
    pub last_cod_oper: Option<Timestamp>,
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct AppointmentBudget {
    day: Option<civil::Date>,
    sent: u32,
    banners: u32,
    no_slots: u32,
    cod_oper_count: u32,
    pub offices_during_restriction: u32,
    episode_offices: Vec<RestrictionOffice>,
    pub episode_history: Vec<RestrictionEpisode>,
    pub distribution_disabled: bool,
    distribution_enabled_today: bool,
    immediate_attempt: bool,
    manual_target: Option<u32>,
    target_override: Option<u32>,
    next_target: Option<u32>,
    last_submission: Option<Timestamp>,
    first_cod_oper: Option<Timestamp>,
    last_cod_oper: Option<Timestamp>,
    restriction_until: Option<Timestamp>,
    windows: Vec<(Timestamp, Timestamp)>,
}

impl AppointmentBudget {
    /// Apply the Python 0.3.x load-time rules to a stored state: adaptive estimates are at least five
    /// attempts; a raised estimate invalidates the planned windows.
    pub fn normalized(mut self) -> Self {
        if self.target_override.is_some_and(|estimate| estimate < ADAPTIVE_FLOOR) {
            self.target_override = Some(ADAPTIVE_FLOOR);
            self.windows.clear();
        }
        if let Some(next) = self.next_target {
            self.next_target = Some(next.max(ADAPTIVE_FLOOR));
        }
        self
    }

    pub fn refresh(&mut self, now: Timestamp, policy: &AppointmentPolicy) {
        let day = crate::time::TimeZone::madrid().to_local_datetime(now).date();
        if self.day != Some(day) {
            self.day = Some(day);
            self.manual_target = None;
            self.sent = 0;
            self.banners = 0;
            self.no_slots = 0;
            self.cod_oper_count = 0;
            self.distribution_disabled = false;
            self.distribution_enabled_today = false;
            self.immediate_attempt = false;
            self.windows.clear();
            self.target_override = self.next_target.take();
        } else if self.windows.first().is_some_and(|(_, end)| now > *end) {
            self.windows = self.plan_windows(now, policy);
        }
    }

    fn plan_windows(&self, now: Timestamp, policy: &AppointmentPolicy) -> Vec<(Timestamp, Timestamp)> {
        let remaining = self.remaining(policy);
        match policy.day_plan() {
            Some(plan) => planned_windows(now, remaining, &plan),
            None => attempt_windows(now, remaining),
        }
        .unwrap_or_default()
    }

    pub fn target(&self, policy: &AppointmentPolicy) -> u32 {
        if policy.day_plan().is_some() {
            return self.manual_target.unwrap_or(policy.daily_target).min(PLANNED_DAY_CAP);
        }
        if let Some(manual) = self.manual_target {
            return manual;
        }
        match self.target_override {
            Some(estimate) if policy.adaptive_target => estimate.max(ADAPTIVE_FLOOR),
            _ => policy.daily_target,
        }
    }

    pub fn remaining(&self, policy: &AppointmentPolicy) -> u32 {
        self.target(policy).saturating_sub(self.sent)
    }

    /// Set (or clear, with `None`) today's manual target. Expires at Madrid midnight.
    pub fn set_daily_target(
        &mut self,
        target: Option<u32>,
        now: Timestamp,
        policy: &AppointmentPolicy,
    ) -> Result<(), BudgetError> {
        if target.is_some_and(|value| value == 0 || value > MAX_MANUAL_TARGET) {
            return Err(BudgetError::InvalidTarget);
        }
        self.refresh(now, policy);
        self.manual_target = target;
        self.windows.clear();
        Ok(())
    }

    pub fn distributes(&self, policy: &AppointmentPolicy) -> bool {
        if policy.day_plan().is_some() {
            return true;
        }
        !self.distribution_disabled && (policy.distribute_attempts || self.distribution_enabled_today)
    }

    /// Today-only choice; overrides the profile's `distribute_attempts` until midnight.
    pub fn set_distribution(&mut self, disabled: bool, now: Timestamp, policy: &AppointmentPolicy) {
        self.refresh(now, policy);
        self.distribution_disabled = disabled;
        self.distribution_enabled_today = !disabled;
        self.windows.clear();
    }

    /// Allow one attempt now: skips the window, keeps the minimum pause.
    pub fn try_now(&mut self, now: Timestamp, policy: &AppointmentPolicy) {
        self.refresh(now, policy);
        self.immediate_attempt = true;
    }

    /// `cod. oper` no longer schedules any pause (owner decision 2026-11-11): the answer is only recorded for the
    /// statistics and the possible-restriction view. Kept so callers need no change; it clears a pause that an
    /// older budget file may still carry.
    pub fn recalculate_restriction(&mut self, _policy: &AppointmentPolicy) {
        self.restriction_until = None;
    }

    /// A copy-mode profile gets its own budget file once the document is known. Today's explicit
    /// choices made before that (manual target, distribution) must survive the swap
    /// (Python `load_bound_budget`). Choices from another Madrid day are ignored.
    pub fn carry_today_choices_from(&mut self, previous: &AppointmentBudget, now: Timestamp, policy: &AppointmentPolicy) {
        self.refresh(now, policy);
        if previous.day != self.day {
            return;
        }
        if let Some(target) = previous.manual_target {
            // Already validated when it was first set.
            let _ = self.set_daily_target(Some(target), now, policy);
        }
        if previous.distribution_disabled || previous.distribution_enabled_today {
            self.set_distribution(previous.distribution_disabled, now, policy);
        }
    }

    /// Adjust state when the profile's policy changes during a search (Python 0.3.2+ `AssistRunner.step`).
    pub fn policy_changed(&mut self, old: &AppointmentPolicy, new: &AppointmentPolicy) {
        if old == new {
            return;
        }
        self.windows.clear();
        self.recalculate_restriction(new);
        if old.adaptive_target && !new.adaptive_target {
            self.manual_target = None;
        }
        if old.distribute_attempts != new.distribute_attempts {
            self.distribution_disabled = false;
            self.distribution_enabled_today = false;
        }
    }

    pub fn restriction_until(&self) -> Option<Timestamp> {
        self.restriction_until
    }

    /// Earliest time the next availability request may be sent; never before `now`.
    pub fn next_submission(&mut self, now: Timestamp, policy: &AppointmentPolicy, hot: bool) -> Timestamp {
        self.refresh(now, policy);
        self.recalculate_restriction(policy);
        let restriction = if self.immediate_attempt { None } else { self.restriction_until };
        let pause =
            SignedDuration::seconds(i64::from(policy.minimum_pause_minutes) * 60).expect("minutes in range");
        let ready = earliest_submission(self.last_submission, restriction, pause)
        .map_or(now, |deadline| now.max(deadline));
        let remaining = self.remaining(policy);
        if let Some(plan) = policy.day_plan() {
            // A planned day never sends more than its target and nothing outside its plan.
            // Without a start for tomorrow (it cannot be computed) a used-up day still waits a full day.
            let tomorrow = next_working_start(now, &plan)
                .or_else(|| now.checked_add_signed(SignedDuration::seconds(86_400)?))
                .unwrap_or(ready);
            if remaining == 0 {
                return tomorrow.max(ready);
            }
            // The quick retry after an office is not taken: every attempt of a planned day is one of ten.
            // The day's first attempt goes at once when the search starts inside the working hours.
            if self.immediate_attempt || (self.sent == 0 && within_working_hours(now, &plan)) {
                return ready;
            }
            if self.windows.is_empty() {
                self.windows = self.plan_windows(now, policy);
            }
            return self
                .windows
                .iter()
                .find(|(_, end)| ready <= *end)
                .map_or(tomorrow.max(ready), |(start, _)| ready.max(*start));
        }
        let distributes = self.distributes(policy);
        if !distributes {
            self.windows.clear();
        }
        if self.immediate_attempt
            || self.first_cod_oper.is_some()
            || self.sent == 0
            || !distributes
            || hot
            || remaining == 0
        {
            return ready;
        }
        if self.windows.is_empty() {
            self.windows = attempt_windows(now, remaining).unwrap_or_default();
        }
        self.windows
            .iter()
            .find(|(_, end)| ready <= *end)
            .map_or(ready, |(start, _)| ready.max(*start))
    }

    pub fn submitted(&mut self, now: Timestamp, policy: &AppointmentPolicy) {
        self.refresh(now, policy);
        self.sent = self.sent.saturating_add(1);
        self.immediate_attempt = false;
        self.last_submission = Some(now);
        self.windows = if self.distributes(policy) {
            self.plan_windows(now, policy)
        } else {
            Vec::new()
        };
    }

    pub fn cod_oper(&mut self, now: Timestamp, policy: &AppointmentPolicy) {
        self.refresh(now, policy);
        self.cod_oper_count = self.cod_oper_count.saturating_add(1);
        self.immediate_attempt = false;
        if self.next_target.is_none() && self.sent > 0 {
            self.next_target = Some((self.sent - 1).max(ADAPTIVE_FLOOR));
        }
        if self.first_cod_oper.is_none() {
            self.offices_during_restriction = 0;
            self.episode_offices.clear();
            self.first_cod_oper = Some(now);
        }
        self.last_cod_oper = Some(now);
    }

    pub fn sent(&self) -> u32 { self.sent }

    pub fn restricted(&self) -> bool { self.first_cod_oper.is_some() }

    pub fn office_during_restriction(&mut self, now: Timestamp, names: Vec<String>) {
        self.offices_during_restriction = self.offices_during_restriction.saturating_add(1);
        self.episode_offices.push(RestrictionOffice { at: now, names, result: None });
    }

    /// Record the appearance of an applicant-page availability banner.
    pub fn record_banner(&mut self) {
        self.banners = self.banners.saturating_add(1);
    }

    /// Finalize the last availability request and any office evidence it produced.
    pub fn record_result(
        &mut self,
        now: Timestamp,
        policy: &AppointmentPolicy,
        kind: PageKind,
        operation_code: bool,
        office_recorded: bool,
    ) {
        if office_recorded {
            let result = if operation_code {
                "cod_oper".to_owned()
            } else {
                serde_json::to_value(kind)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_default()
            };
            self.record_office_result(result);
        }
        if operation_code {
            self.cod_oper(now, policy);
        } else {
            if kind != PageKind::Booking {
                self.no_slots = self.no_slots.saturating_add(1);
            }
            self.ordinary_result(now);
        }
    }

    /// Attach the result to the most recent office recorded in the open episode.
    pub fn record_office_result(&mut self, result: String) {
        if let Some(office) = self.episode_offices.last_mut() {
            office.result = Some(result);
        }
    }

    pub fn ordinary_result(&mut self, now: Timestamp) {
        if let Some(first) = self.first_cod_oper.take() {
            self.episode_history.push(RestrictionEpisode {
                first,
                last: self.last_cod_oper.take().unwrap_or(first),
                recovered: now,
                offices: std::mem::take(&mut self.episode_offices),
            });
            if self.episode_history.len() > 30 {
                self.episode_history.drain(..self.episode_history.len() - 30);
            }
        }
        self.last_cod_oper = None;
        self.restriction_until = None;
    }

    pub fn summary(&mut self, now: Timestamp, policy: &AppointmentPolicy, hot: bool) -> BudgetSummary {
        let ready = self.next_submission(now, policy, hot);
        let planned = policy.day_plan().is_some();
        let attempt_window = if (self.sent > 0 || planned)
            && !self.immediate_attempt
            && self.distributes(policy)
            && !hot
            && self.first_cod_oper.is_none()
            && self.remaining(policy) > 0
        {
            self.windows.iter().find(|(start, end)| *start <= ready && ready <= *end).copied()
        } else {
            None
        };
        let wait_reason = (ready > now).then(|| {
            let minimum = self.last_submission.and_then(|last| {
                let pause = SignedDuration::seconds(i64::from(policy.minimum_pause_minutes) * 60)?;
                last.checked_add_signed(pause)
            });
            if planned && self.remaining(policy) == 0 {
                WaitReason::DayDone
            } else if !self.immediate_attempt && self.restriction_until.is_some_and(|until| until >= ready) {
                WaitReason::CodOper
            } else if minimum.is_some_and(|minimum| minimum >= ready) {
                WaitReason::MinimumPause
            } else {
                WaitReason::Window
            }
        });
        let target_source = if self.manual_target.is_some() {
            TargetSource::Manual
        } else if planned {
            TargetSource::Base
        } else if policy.adaptive_target && self.target_override.is_some() {
            TargetSource::Adaptive
        } else {
            TargetSource::Base
        };
        BudgetSummary {
            wait_reason,
            attempt_window,
            target_source,
            manual_target: self.manual_target,
            adaptive_enabled: policy.adaptive_target,
            adaptive_target: self.target_override.map(|estimate| estimate.max(ADAPTIVE_FLOOR)),
            base_target: policy.daily_target,
            target: self.target(policy),
            sent: self.sent,
            remaining: self.remaining(policy),
            disabled: !self.distributes(policy),
            banners: self.banners,
            no_slots: self.no_slots,
            immediate_attempt: self.immediate_attempt,
            cod_oper_count: self.cod_oper_count,
            ready,
            restricted: self.first_cod_oper.is_some(),
            offices: self.offices_during_restriction,
            next_target: self.next_target,
            episode_history: self.episode_history.clone(),
            episode_offices: self.episode_offices.clone(),
            first_cod_oper: self.first_cod_oper,
            last_cod_oper: self.last_cod_oper,
        }
    }
}
