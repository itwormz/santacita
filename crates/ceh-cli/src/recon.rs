//! Pure pacing, retry and stop logic for the offline `recon_probe` tool.
//! No browser session, no network: every function is driven by explicit timestamps and by
//! page structures already recorded on disk (`ceh_browser::learning::LearningPage` data).

use std::collections::VecDeque;

use ceh_browser::learning::LearningControl;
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

/// The office outcome fixed by the observed page kind and the driver's hold reason:
/// `Some("yes")` once the applicant form is reached (slots offered or not), `Some("no")`
/// when the selected office does not offer the service, `Some("office_not_found")` when
/// the office is absent from the page. `None` while neither fact is settled.
pub fn office_outcome(kind: PageKind, hold_reason: Option<&str>) -> Option<&'static str> {
    match kind {
        PageKind::Applicant | PageKind::ApplicantNoSlots => Some("yes"),
        _ => match hold_reason {
            Some("service_not_offered") => Some("no"),
            Some("office_not_found") => Some("office_not_found"),
            _ => None,
        },
    }
}

/// The file name of the `index`-th recorded page inside a folder (`0000.json`, `0001.json`, …).
pub fn page_file_name(index: u32) -> String {
    format!("{index:04}.json")
}

/// The UTC `YYYY-MM-DD` folder name for the default output directory, from a wall-clock stamp.
pub fn date_folder(unix_ms: u64) -> String {
    let (year, month, day) = civil_from_days((unix_ms / 86_400_000) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant's `civil_from_days`: days since 1970-01-01 to a proleptic Gregorian date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// `--offices`: `all` (case- and space-tolerant) means every office on the page (`None`);
/// otherwise the `;`-separated exact labels, trimmed, empty entries dropped. An entry list
/// that ends up empty also means `all`.
pub fn parse_offices(raw: &str) -> Option<Vec<String>> {
    if raw.trim().eq_ignore_ascii_case("all") {
        return None;
    }
    let list: Vec<String> = raw
        .split(';')
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .collect();
    (!list.is_empty()).then_some(list)
}

/// The two service labels the site shows for `recoger` (with and without the accent).
const RECOGER_LABELS: [&str; 2] = [
    "POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
    "POLICÍA-RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)",
];

/// The exact service option text as the site shows it for the `recoger` procedure: the first
/// `options` entry whose normalised label (case, Spanish diacritics, spacing around `-`,
/// repeated and edge spaces — the same rules the page script applies) equals one of the known
/// labels. `None` when the service select is not visible on the recorded page.
pub fn service_signature(options: &[String]) -> Option<String> {
    options.iter().find(|option| {
        RECOGER_LABELS
            .iter()
            .any(|label| normalise_label(label) == normalise_label(option))
    })
    .cloned()
}

/// Mirrors `ceh_browser::interaction::selection::normalise_label` (private there): strip the
/// Spanish diacritics, lowercase, trim the parts around `-` and collapse whitespace.
fn normalise_label(label: &str) -> String {
    let stripped: String = label
        .chars()
        .map(|c| match c {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
            'Ñ' | 'ñ' => 'n',
            'Ç' | 'ç' => 'c',
            other => other,
        })
        .collect();
    stripped
        .to_lowercase()
        .split('-')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The office `<select>` that shares the service form (the `prefilter` of the recognition
/// snapshot), read back from the controls recorded by `learning::read_page`: the first
/// non-disabled `sede`/`idSede` select whose form (by action) also holds a `tramiteGrupo[`
/// service select. Returns the office labels and the service labels in page order, `None`
/// when the page has no such select (the separate-office layout).
pub fn recorded_prefilter_options(controls: &[LearningControl]) -> Option<(Vec<String>, Vec<String>)> {
    let service = controls
        .iter()
        .find(|control| control.tag == "select" && control.id.starts_with("tramiteGrupo["))?;
    let office = controls.iter().find(|control| {
        control.tag == "select"
            && !control.disabled
            && control.form == service.form
            && (control.id == "sede" || control.id == "idSede" || control.name == "sede" || control.name == "idSede")
    })?;
    let labels = |control: &LearningControl| {
        control.options.iter().map(|option| option.label.clone()).collect::<Vec<_>>()
    };
    Some((labels(office), labels(service)))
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
    fn office_outcome_reads_the_fixed_page_facts() {
        assert_eq!(office_outcome(PageKind::Applicant, None), Some("yes"));
        assert_eq!(office_outcome(PageKind::ApplicantNoSlots, None), Some("yes"));
        // A hold reason names the fact even while the flow still shows an earlier page kind.
        assert_eq!(
            office_outcome(PageKind::Procedure, Some("service_not_offered")),
            Some("no")
        );
        assert_eq!(
            office_outcome(PageKind::Procedure, Some("office_not_found")),
            Some("office_not_found")
        );
        // Nothing settled yet: neither the form nor one of the two fixed facts.
        assert_eq!(office_outcome(PageKind::Procedure, None), None);
        assert_eq!(office_outcome(PageKind::Loading, Some("office_count_zero")), None);
    }

    #[test]
    fn page_file_name_zero_pads() {
        assert_eq!(page_file_name(0), "0000.json");
        assert_eq!(page_file_name(42), "0042.json");
    }

    #[test]
    fn date_folder_is_the_utc_day() {
        assert_eq!(date_folder(0), "1970-01-01");
        assert_eq!(date_folder(86_399_999), "1970-01-01");
        assert_eq!(date_folder(86_400_000), "1970-01-02");
        assert_eq!(date_folder(1_700_000_000_000), "2023-11-14");
        // First day after the leap day of a leap year.
        assert_eq!(date_folder(1_709_251_200_000), "2024-03-01");
    }

    #[test]
    fn parse_offices_all_and_semicolon_list() {
        assert_eq!(parse_offices("all"), None);
        assert_eq!(parse_offices(" All "), None);
        assert_eq!(parse_offices(""), None);
        assert_eq!(parse_offices(" ; "), None);
        assert_eq!(
            parse_offices("Madrid - Alcobendas; Getafe ;"),
            Some(vec![
                "Madrid - Alcobendas".to_string(),
                "Getafe".to_string(),
            ])
        );
    }

    #[test]
    fn service_signature_matches_both_site_spellings_after_normalising() {
        let options = [
            "Seleccionar".to_string(),
            "POLICÍA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO  (TIE)".to_string(),
        ];
        // The accented site spelling with extra spaces around `-` and inside the label.
        assert_eq!(
            service_signature(&options).as_deref(),
            Some("POLICÍA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO  (TIE)")
        );
        let plain = ["policia-recogida de tarjeta de identidad de extranjero (tie)".to_string()];
        assert_eq!(service_signature(&plain), plain.first().cloned());
        assert_eq!(service_signature(&["Otra".to_string()]), None);
        assert_eq!(service_signature(&[]), None);
    }

    fn control(tag: &str, id: &str, name: &str, form: &str, disabled: bool, labels: &[&str]) -> LearningControl {
        LearningControl {
            tag: tag.into(),
            kind: tag.into(),
            id: id.into(),
            name: name.into(),
            label: String::new(),
            form: form.into(),
            disabled,
            options: labels
                .iter()
                .map(|label| ceh_browser::learning::LearningOption {
                    value: (*label).into(),
                    label: (*label).into(),
                    selected: false,
                })
                .collect(),
        }
    }

    #[test]
    fn recorded_prefilter_options_finds_the_same_form_office_select() {
        let controls = [
            control("select", "idProvincia", "", "/icpplus/acEntrada", false, &["Madrid"]),
            control("select", "selectSede", "sede", "/icpplus/acInfo", false, &["", "Selecciona una sede", "Madrid - Alcobendas"]),
            control("select", "tramiteGrupo[0]", "", "/icpplus/acInfo", false, &["POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)"]),
        ];
        let (offices, services) = recorded_prefilter_options(&controls).expect("same form");
        assert_eq!(offices, ["", "Selecciona una sede", "Madrid - Alcobendas"]);
        assert_eq!(services, ["POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)"]);
        assert_eq!(office_targets(&offices), ["Madrid - Alcobendas"]);
    }

    #[test]
    fn recorded_prefilter_options_is_none_for_the_separate_office_page() {
        // The `#idSede` select sits in another form than the service select.
        let controls = [
            control("select", "tramiteGrupo[0]", "", "/icpplus/acInfo", false, &["Otra"]),
            control("select", "idSede", "", "/icpplus/acOpcDirect", false, &["Getafe"]),
            // A disabled sede select in the service form does not count either.
            control("select", "sede", "", "/icpplus/acInfo", true, &["Alcobendas"]),
        ];
        assert_eq!(recorded_prefilter_options(&controls), None);
        assert_eq!(recorded_prefilter_options(&[]), None);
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
