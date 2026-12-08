//! Pure pacing, retry and stop logic for the offline `recon_probe` tool.
//! No browser, no network: every function is driven by explicit timestamps.

use std::collections::VecDeque;

use ceh_core::model::PageKind;
use serde::{Deserialize, Serialize};

/// Rolling-window limiter: at most `max` page loads in any `window_ms`.
#[derive(Debug, Clone)]
pub struct LoadLimiter {
    window_ms: u64,
    max: usize,
    stamps: VecDeque<u64>,
}

impl Default for LoadLimiter {
    fn default() -> Self {
        Self::new(5, 60_000)
    }
}

impl LoadLimiter {
    pub fn new(max: usize, window_ms: u64) -> Self {
        Self {
            window_ms,
            max,
            stamps: VecDeque::new(),
        }
    }

    /// Milliseconds to wait before the next load is allowed at `now_ms`
    /// (0 when a load may happen immediately).
    pub fn wait_needed(&self, now_ms: u64) -> u64 {
        let fresh: Vec<u64> = self
            .stamps
            .iter()
            .filter(|t| now_ms.saturating_sub(**t) < self.window_ms)
            .copied()
            .collect();
        if fresh.len() < self.max {
            return 0;
        }
        // `stamps` is chronological, so `fresh[0]` is the oldest in-window load.
        (fresh[0] + self.window_ms).saturating_sub(now_ms)
    }

    /// Register that a load happened at `now_ms`.
    pub fn record(&mut self, now_ms: u64) {
        while let Some(front) = self.stamps.front() {
            if now_ms.saturating_sub(*front) >= self.window_ms {
                self.stamps.pop_front();
            } else {
                break;
            }
        }
        self.stamps.push_back(now_ms);
    }
}

/// What the 429 backoff wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Sleep this many seconds, then continue.
    Wait(u64),
    /// Give up on the whole run.
    StopRun,
}

const BACKOFF_STEPS_SECS: [u64; 4] = [60, 120, 240, 600];
const MAX_CEILING_HITS: usize = 3;

/// Escalating pause for HTTP 429 responses: 60, 120, 240, 600, 600… seconds.
/// Three consecutive waits at the 600 s ceiling stop the run.
#[derive(Debug, Clone, Default)]
pub struct Backoff429 {
    step: usize,
    ceiling_hits: usize,
}

impl Backoff429 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_rate_limited(&mut self) -> Next {
        let last = BACKOFF_STEPS_SECS.len() - 1;
        let secs = BACKOFF_STEPS_SECS[self.step.min(last)];
        if self.step < last {
            self.step += 1;
        }
        if secs == BACKOFF_STEPS_SECS[last] {
            self.ceiling_hits += 1;
            if self.ceiling_hits >= MAX_CEILING_HITS {
                return Next::StopRun;
            }
        }
        Next::Wait(secs)
    }

    /// A successful load resets both the step and the ceiling counter.
    pub fn on_success(&mut self) {
        self.step = 0;
        self.ceiling_hits = 0;
    }
}

/// Which browser the recon run is currently driving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Firefox,
    Camoufox,
}

/// What the block policy wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockNext {
    /// Move to Camoufox and keep the run going on that browser.
    SwitchToCamoufox,
    /// Reset the Camoufox profile and retry the same office.
    ResetCamoufoxProfile,
    /// Give up on the whole run.
    StopRun,
}

const MAX_RESETS_PER_OFFICE: usize = 2;

/// Escalation when the site blocks the browser: first switch Firefox →
/// Camoufox, then reset the Camoufox profile and go on; when the same office is
/// blocked again after two resets in a row (no successful pass between them), the run stops.
#[derive(Debug, Clone)]
pub struct BlockPolicy {
    browser: Browser,
    resets: usize,
}

impl Default for BlockPolicy {
    fn default() -> Self {
        Self::new(Browser::Firefox)
    }
}

impl BlockPolicy {
    pub fn new(browser: Browser) -> Self {
        Self { browser, resets: 0 }
    }

    pub fn browser(&self) -> Browser {
        self.browser
    }

    pub fn on_blocked(&mut self, _office: &str) -> BlockNext {
        match self.browser {
            Browser::Firefox => {
                self.browser = Browser::Camoufox;
                BlockNext::SwitchToCamoufox
            }
            Browser::Camoufox => {
                self.resets += 1;
                if self.resets > MAX_RESETS_PER_OFFICE {
                    return BlockNext::StopRun;
                }
                BlockNext::ResetCamoufoxProfile
            }
        }
    }

    /// A completed office clears the consecutive-reset counter.
    pub fn on_office_done(&mut self) {
        self.resets = 0;
    }
}

/// What the per-office retry policy wants after a CAPTCHA / server error /
/// expired session: retry the office once, then record `error:<kind>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryNext {
    Retry,
    Fail(String),
}

#[derive(Debug, Clone, Default)]
pub struct RetryPolicy {
    attempted: bool,
}

impl RetryPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_error(&mut self, kind: &str) -> RetryNext {
        if self.attempted {
            return RetryNext::Fail(format!("error:{kind}"));
        }
        self.attempted = true;
        RetryNext::Retry
    }

    /// Start tracking retries for a new office.
    pub fn reset(&mut self) {
        self.attempted = false;
    }
}

/// Whether `recon_probe` may perform page effects (clicks, inputs) on a page
/// of this kind. Everything from the applicant form onwards is off-limits;
/// only the pre-form pages (province/start, procedure/service, loading and
/// informational/error states) are safe to act on.
pub fn may_execute(kind: PageKind) -> bool {
    match kind {
        PageKind::Applicant
        | PageKind::ApplicantNoSlots
        | PageKind::Auth
        | PageKind::AuthWait
        | PageKind::Captcha
        | PageKind::Booking
        | PageKind::Contact
        | PageKind::RequestMenu
        | PageKind::RequestNoSlots
        | PageKind::RequestNoSlotsRestart
        | PageKind::PostContactNoSlots
        | PageKind::Office => false,
        PageKind::Province
        | PageKind::Procedure
        | PageKind::Loading
        | PageKind::Expired
        | PageKind::ServerError
        | PageKind::Blocked
        | PageKind::RateLimited
        | PageKind::Unreachable
        | PageKind::Unknown => true,
    }
}

/// Keep only real offices from `<select>` options: drop empty values,
/// "Selecciona…"/"Seleccione…"/"Elija…" placeholders and "Cualquier oficina"
/// (case- and accent-insensitive), preserving order and exact text.
pub fn office_targets(options: &[String]) -> Vec<String> {
    options
        .iter()
        .filter(|option| {
            let trimmed = option.trim();
            if trimmed.is_empty() {
                return false;
            }
            let folded = fold(trimmed);
            !folded.starts_with("selecciona")
                && !folded.starts_with("seleccione")
                && !folded.starts_with("elija")
                && folded != "cualquier oficina"
        })
        .cloned()
        .collect()
}

fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'Á' | 'á' => 'a',
            'É' | 'é' => 'e',
            'Í' | 'í' => 'i',
            'Ó' | 'ó' => 'o',
            'Ú' | 'ú' | 'Ü' | 'ü' => 'u',
            'Ñ' | 'ñ' => 'n',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Per-office outcome: "yes" | "no" | "office_not_found" | "error:<kind>".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeResult {
    pub office: String,
    pub service: String,
    pub lot: Option<String>,
}

/// Progress document written after each office so a run can be resumed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub province: String,
    pub layout: Option<String>,
    pub offices: Vec<OfficeResult>,
}

impl Progress {
    /// First target office without a recorded result, for `--resume`.
    pub fn next_office<'a>(&self, targets: &'a [String]) -> Option<&'a String> {
        targets
            .iter()
            .find(|target| !self.offices.iter().any(|done| &done.office == *target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ceh_core::model::PageKind;

    #[test]
    fn load_limiter_allows_five_then_waits_until_first_expires() {
        let mut limiter = LoadLimiter::default();
        for _ in 0..5 {
            assert_eq!(limiter.wait_needed(0), 0);
            limiter.record(0);
        }
        // 6th load must wait the full window from the first recorded load.
        assert_eq!(limiter.wait_needed(0), 60_000);
        assert_eq!(limiter.wait_needed(59_999), 1);
        assert_eq!(limiter.wait_needed(60_000), 0);
    }

    #[test]
    fn load_limiter_window_slides() {
        let mut limiter = LoadLimiter::default();
        for secs in [0, 10, 20, 30, 40] {
            assert_eq!(limiter.wait_needed(secs * 1_000), 0);
            limiter.record(secs * 1_000);
        }
        // At t=45s the oldest in-window load is t=0 → wait until t=60s.
        assert_eq!(limiter.wait_needed(45_000), 15_000);
        // Once t=0 falls out, the window holds t=10..40 → one slot free.
        assert_eq!(limiter.wait_needed(60_000), 0);
        limiter.record(60_000);
        // Now the oldest in-window load is t=10s → next allowed at t=70s.
        assert_eq!(limiter.wait_needed(65_000), 5_000);
    }

    #[test]
    fn backoff_escalates_to_ceiling_and_stops_after_three_hits() {
        let mut backoff = Backoff429::new();
        assert_eq!(backoff.on_rate_limited(), Next::Wait(60));
        assert_eq!(backoff.on_rate_limited(), Next::Wait(120));
        assert_eq!(backoff.on_rate_limited(), Next::Wait(240));
        assert_eq!(backoff.on_rate_limited(), Next::Wait(600));
        assert_eq!(backoff.on_rate_limited(), Next::Wait(600));
        assert_eq!(backoff.on_rate_limited(), Next::StopRun);
    }

    #[test]
    fn backoff_success_resets_escalation_and_ceiling_hits() {
        let mut backoff = Backoff429::new();
        assert_eq!(backoff.on_rate_limited(), Next::Wait(60));
        assert_eq!(backoff.on_rate_limited(), Next::Wait(120));
        backoff.on_success();
        assert_eq!(backoff.on_rate_limited(), Next::Wait(60));
        // Ceiling hits reset too: two more waits at 600 are still allowed.
        let mut backoff = Backoff429::new();
        for _ in 0..3 {
            backoff.on_rate_limited();
        }
        assert_eq!(backoff.on_rate_limited(), Next::Wait(600));
        backoff.on_success();
        assert_eq!(backoff.on_rate_limited(), Next::Wait(60));
    }

    #[test]
    fn block_policy_switches_then_resets_then_stops() {
        let mut policy = BlockPolicy::new(Browser::Firefox);
        assert_eq!(policy.on_blocked("Madrid"), BlockNext::SwitchToCamoufox);
        assert_eq!(policy.browser(), Browser::Camoufox);
        assert_eq!(policy.on_blocked("Madrid"), BlockNext::ResetCamoufoxProfile);
        assert_eq!(policy.on_blocked("Madrid"), BlockNext::ResetCamoufoxProfile);
        // Blocked again after two resets in a row on the same office: the run stops.
        assert_eq!(policy.on_blocked("Madrid"), BlockNext::StopRun);
    }

    #[test]
    fn block_policy_reset_counter_clears_between_offices() {
        let mut policy = BlockPolicy::new(Browser::Camoufox);
        assert_eq!(policy.on_blocked("Madrid"), BlockNext::ResetCamoufoxProfile);
        policy.on_office_done();
        // Fresh office: two resets are allowed again before stopping.
        assert_eq!(policy.on_blocked("Barcelona"), BlockNext::ResetCamoufoxProfile);
        assert_eq!(policy.on_blocked("Barcelona"), BlockNext::ResetCamoufoxProfile);
        assert_eq!(policy.on_blocked("Barcelona"), BlockNext::StopRun);
    }

    #[test]
    fn retry_policy_retries_once_then_fails_with_kind() {
        let mut policy = RetryPolicy::new();
        assert_eq!(policy.on_error("captcha"), RetryNext::Retry);
        assert_eq!(
            policy.on_error("captcha"),
            RetryNext::Fail("error:captcha".to_string())
        );
        policy.reset();
        assert_eq!(policy.on_error("expired"), RetryNext::Retry);
    }

    #[test]
    fn may_execute_covers_every_page_kind() {
        // Every variant listed; `may_execute` itself matches without `_`, so a new variant fails to compile there.
        let before_form = [
            (PageKind::Province, true),
            (PageKind::Procedure, true),
            (PageKind::Loading, true),
            (PageKind::Expired, true),
            (PageKind::ServerError, true),
            (PageKind::Blocked, true),
            (PageKind::RateLimited, true),
            (PageKind::Unreachable, true),
            (PageKind::Unknown, true),
            (PageKind::Auth, false),
            (PageKind::AuthWait, false),
            (PageKind::Applicant, false),
            (PageKind::ApplicantNoSlots, false),
            (PageKind::RequestMenu, false),
            (PageKind::RequestNoSlots, false),
            (PageKind::RequestNoSlotsRestart, false),
            (PageKind::PostContactNoSlots, false),
            (PageKind::Office, false),
            (PageKind::Contact, false),
            (PageKind::Booking, false),
            (PageKind::Captcha, false),
        ];
        for (kind, expected) in before_form {
            assert_eq!(may_execute(kind), expected, "kind {kind:?}");
        }
    }

    #[test]
    fn office_targets_drops_placeholders_keeps_order_and_text() {
        let options = [
            String::new(),
            "   ".to_string(),
            "Selecciona una provincia".to_string(),
            "SELECCIONE…".to_string(),
            "Elija una opción".to_string(),
            "Cualquier Oficina".to_string(),
            "CUALQUIER OFICINA".to_string(),
            "Madrid - Alcobendas".to_string(),
            "Barcelona - Sant Adrià de Besòs".to_string(),
        ];
        assert_eq!(
            office_targets(&options),
            vec![
                "Madrid - Alcobendas".to_string(),
                "Barcelona - Sant Adrià de Besòs".to_string(),
            ]
        );
    }

    #[test]
    fn progress_roundtrips_and_resumes_at_first_missing_office() {
        let progress = Progress {
            province: "madrid".to_string(),
            layout: Some("icp_plus".to_string()),
            offices: vec![
                OfficeResult {
                    office: "Alcobendas".to_string(),
                    service: "yes".to_string(),
                    lot: Some("2026/209".to_string()),
                },
                OfficeResult {
                    office: "Getafe".to_string(),
                    service: "office_not_found".to_string(),
                    lot: None,
                },
            ],
        };
        let json = serde_json::to_string(&progress).unwrap();
        let parsed: Progress = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, progress);

        let targets = [
            "Alcobendas".to_string(),
            "Getafe".to_string(),
            "Mostoles".to_string(),
        ];
        assert_eq!(
            parsed.next_office(&targets).map(String::as_str),
            Some("Mostoles")
        );

        let all_done: Progress = Progress {
            province: "madrid".to_string(),
            layout: None,
            offices: targets
                .iter()
                .map(|office| OfficeResult {
                    office: office.clone(),
                    service: "no".to_string(),
                    lot: None,
                })
                .collect(),
        };
        assert_eq!(all_done.next_office(&targets), None);
    }
}
