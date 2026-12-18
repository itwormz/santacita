//! Owned browser sessions and their search loop.
use super::{Control, LiveCommand, Message, SearchSnapshot};
use ceh_browser::{
    DispatchGate,
    firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease},
    session_driver::SessionDriver,
};
use ceh_core::{
    budget_commands::{BudgetCommand, apply_budget_command},
    control::ControlMode,
    flow::FlowEffect,
    journal::{JournalEvent, JournalMode, PageJournal},
    model::*,
    statistics::{CounterKind, EventScope},
    time::Timestamp,
};
use ceh_store::live::LiveStatistics;
use serde_json::json;
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
/// Whole days since the app created its persistent browser profile of `key`, when known.
fn profile_age_days(root: &Path, key: &str, browser: &str) -> Option<u64> {
    let prefix = match Engine::of(browser) {
        Some(Engine::Chromium(ceh_browser::firefox::ProfileKind::Brave)) => "brave",
        Some(Engine::Chromium(ceh_browser::firefox::ProfileKind::Edge)) => "edge",
        Some(Engine::Chromium(ceh_browser::firefox::ProfileKind::Chromium)) => "chromium",
        Some(Engine::Chromium(_)) => "chrome",
        _ => "firefox",
    };
    let marker = root.join("browser-profiles").join(format!("{prefix}-{key}")).join("ceh-owned-profile");
    let created = std::fs::metadata(marker).ok()?.created().ok()?;
    Some(std::time::SystemTime::now().duration_since(created).ok()?.as_secs() / 86_400)
}
/// Whether the page reports itself hidden (the window is behind other windows or minimised).
fn window_hidden(connection: &mut ceh_browser::bidi::BidiConnection, context: &str) -> bool {
    connection
        .call("script.evaluate", json!({"expression":"document.visibilityState","target":{"context":context},"awaitPromise":false}))
        .ok()
        .and_then(|v| v["result"]["value"].as_str().map(|s| s == "hidden"))
        .unwrap_or(false)
}
fn observation_retry_ms(attempt: u32) -> u64 {
    if attempt < 5 { 500 } else { 30_000 }
}
pub(super) fn terminal_change(
    requested_stop: bool,
    failed: bool,
    sound: bool,
) -> crate::session_presentation::PresentationChange {
    use crate::session_presentation::{PresentationChange, SoundCommand};
    let error = failed && !requested_stop;
    PresentationChange {
        icon: Some(if error {
            crate::presentation::IconStatus::Error
        } else {
            crate::presentation::IconStatus::Idle
        }),
        sound: if error && sound {
            SoundCommand::Play
        } else {
            SoundCommand::Stop
        },
    }
}
fn apply_worker_control(
    driver: &mut SessionDriver,
    gate: &DispatchGate,
    message: &Message,
    now: u64,
) -> Result<(), &'static str> {
    match message.command {
        Control::Pause => {
            driver.pause(now).map_err(|_| "search_control_failed")?;
        }
        Control::Resume => {
            let snapshot = driver.resume(now).map_err(|_| "search_control_failed")?;
            let _ = gate.clear_interrupt(&snapshot, message.generation);
        }
        Control::Stop => {}
    }
    Ok(())
}
/// Save the report of a stop from what the search remembers; `None` when it never got as far as a page.
pub(super) fn save_stop_report(root: &Path, home: &str, reason: &str, summary: &str, now: Timestamp) -> Option<String> {
    crate::startup_report::save_session_stop(root, home, crate::session_report::stop_snapshot(reason, summary, now)?, now)
}
/// Save the report a stop asked for, when one is due. A failed save stays pending and is tried again after a delay,
/// for as long as the search runs.
fn save_pending_report(root: &Path, state: &Mutex<SearchSnapshot>, pending: &mut crate::session_report::PendingReport) {
    save_pending_report_at(root, state, pending, Instant::now());
}
fn save_pending_report_at(root: &Path, state: &Mutex<SearchSnapshot>, pending: &mut crate::session_report::PendingReport, now: Instant) {
    let home = crate::home_dir();
    let saved = pending.try_save(now, |report| {
        crate::current_time().ok().and_then(|at| crate::startup_report::save_session_stop(root, &home, report.clone(), at))
    });
    if let Some(id) = saved {
        let _ = update(state, |s| s.report_id = Some(id));
    }
}
fn attention_state(
    previous: bool,
    page_changed: bool,
    manual: bool,
    effects: &[FlowEffect],
) -> bool {
    manual
        || effects.contains(&FlowEffect::Alert)
        || effects.contains(&FlowEffect::Hold)
        || (previous && !page_changed && !effects.contains(&FlowEffect::Silence))
}
/// Whether a step does something on the page (not only a wait or a read): such a step going through clears
/// the participation mark a page that changed under an earlier action left.
fn acts_on_page(effects: &[FlowEffect]) -> bool {
    effects.iter().any(|effect| matches!(effect,
        FlowEffect::AcceptCookies { .. } | FlowEffect::SelectCertificate { .. } | FlowEffect::SelectClaveMethod { .. }
            | FlowEffect::EnterAuthentication { .. } | FlowEffect::Prepare { .. } | FlowEffect::Activate { .. }
            | FlowEffect::Reload { .. }))
        && !effects.iter().any(|effect| matches!(effect, FlowEffect::Alert | FlowEffect::Hold))
}
fn unit_sample()->f64{
 let bytes=uuid::Uuid::new_v4();let mut first=[0u8;8];first.copy_from_slice(&bytes.as_bytes()[..8]);u64::from_le_bytes(first) as f64/u64::MAX as f64
}
fn wall() -> Result<i64, &'static str> {
    crate::current_time().map(|v| v.as_millis())
}
/// Publish today's budget summary to the window (called every tick of the search loop).
fn publish_budget(
    state: &Mutex<SearchSnapshot>,
    budget: &mut ceh_core::appointment_budget::AppointmentBudget,
    now: Timestamp,
    policy: &ceh_core::appointment_budget::AppointmentPolicy,
    hot: bool,
) -> Result<(), &'static str> {
    let summary = budget.summary(now, policy, hot);
    update(state, |s| s.appointment_budget = Some(summary))
}
pub(super) fn clear_budget(state: &Mutex<SearchSnapshot>) -> Result<(), &'static str> {
    update(state, |s| s.appointment_budget = None)
}
pub(super) fn update(
    state: &Mutex<SearchSnapshot>,
    f: impl FnOnce(&mut SearchSnapshot),
) -> Result<(), &'static str> {
    let mut s = state.lock().map_err(|_| "search_unavailable")?;
    f(&mut s);
    s.revision = s.revision.wrapping_add(1);
    Ok(())
}
fn mark_worker_tick(state: &Mutex<SearchSnapshot>) -> Result<(), &'static str> {
    state.lock().map_err(|_| "search_unavailable")?.worker_tick = Some(Instant::now());
    Ok(())
}
#[allow(clippy::too_many_arguments)]
/// The browser a search profile drives: Firefox over WebDriver BiDi, Chrome, Brave, Chromium or Edge over CDP.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Firefox,
    Chromium(ceh_browser::firefox::ProfileKind),
}
impl Engine {
    pub fn of(browser: &str) -> Option<Self> {
        use ceh_browser::firefox::ProfileKind;
        match browser {
            "firefox" => Some(Self::Firefox),
            "chrome" => Some(Self::Chromium(ProfileKind::Chrome)),
            "brave" => Some(Self::Chromium(ProfileKind::Brave)),
            "chromium" => Some(Self::Chromium(ProfileKind::Chromium)),
            "edge" if cfg!(target_os = "windows") => Some(Self::Chromium(ProfileKind::Edge)),
            _ => None,
        }
    }
    pub fn kind(self) -> ceh_browser::firefox::ProfileKind {
        match self {
            Self::Firefox => ceh_browser::firefox::ProfileKind::Firefox,
            Self::Chromium(kind) => kind,
        }
    }
    /// The browser's name in a diagnostic report.
    pub fn family(self) -> &'static str {
        use ceh_browser::firefox::ProfileKind;
        match self.kind() {
            ProfileKind::Firefox => "firefox",
            ProfileKind::Chrome => "chrome",
            ProfileKind::Brave => "brave",
            ProfileKind::Chromium => "chromium",
            ProfileKind::Edge => "edge",
        }
    }
}
/// How one browser session ended: for good, or with a restart the core asked for (`Recover{Restart}`).
enum SessionEnd {
    Finished,
    BrowserLost,
    NewSession(crate::restart::RestartRequest),
}
/// The search of one start: browser sessions one after another until the person stops it. A block (profile
/// cleared) or a Cl@ve error ends a session and starts the next one, as Python `run_assist` does.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    root: &Path,
    profile: ceh_core::profiles::ProfileDraft,
    mut timings: ceh_core::timings::AssistTimings,
    mut appointment_policy: ceh_core::appointment_budget::AppointmentPolicy,
    receiver: &mpsc::Receiver<Message>,
    live: &mpsc::Receiver<LiveCommand>,
    notifications: &mut crate::notification_worker::LiveNotifications,
    shared_gate: &Mutex<Option<DispatchGate>>,
    cancelled: &AtomicBool,
    state: &Mutex<SearchSnapshot>,
    window: &tauri::WebviewWindow,
    sound: &Mutex<crate::sound::SoundPlayback>,
    close_browser: &AtomicBool,
) -> Result<(), &'static str> {
    // The journal and the recovery counters belong to the whole search, not to one browser.
    let mut journal = PageJournal::new();
    let started_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    // The rows are kept between runs so the Work tab can show the profile's earlier log.
    let mut log = crate::journal_log::JournalLog::open(root, &profile.id, started_ms);
    let mut carry = ceh_core::flow::RecoveryCarry::default();
    // New browsers started in a row because the browser could not verify the site's certificate.
    let mut certificate_restarts = CertificateRestarts::default();
    // Actions the browser did not complete, recovered with a new pass or a new browser (a few in a row at most).
    let mut failures = crate::restart::ActionFailure::default();
    // Another installed browser a block can move the search to (the profile option decides whether it does).
    let installed: Vec<&'static str> = ceh_browser::discovery::discover_installed()
        .iter()
        .filter(|b| b.support == ceh_browser::discovery::Support::Supported && Engine::of(b.family.id()).is_some())
        .map(|b| b.family.id())
        .collect();
    let other = crate::restart::other_browser(&profile.browser, &installed).map(str::to_owned);
    timings.set_other_browser(other.is_some());
    let mut current = profile.browser.clone();
    loop {
        mark_worker_tick(state)?;
        // What a search remembers belongs to one browser: a replacement browser starts with an empty memory, so a launch
        // that fails cannot leave the previous browser's report.
        crate::session_report::begin();
        SITE_REACHED.store(false, Ordering::Release);
        let mut session_profile = profile.clone();
        session_profile.browser = current.clone();
        let changed = current != profile.browser;
        let end = run_session(
            root, session_profile, changed, &mut timings, &mut appointment_policy, receiver, live, notifications,
            shared_gate, cancelled, state, window, sound, close_browser, &mut journal, &mut log, &mut carry, &mut failures,
        )?;
        match end {
            SessionEnd::Finished => return Ok(()),
            SessionEnd::BrowserLost => {
                let stopped = cancelled.load(Ordering::Acquire);
                let event = if stopped { JournalEvent::Finish } else { JournalEvent::BrowserLost };
                journal.event(event, None, None, stopped, wall()?)
                    .map_err(|_| "search_unavailable")?;
                if let Some(log) = log.as_mut() {
                    log.record(journal.rows());
                }
                update(state, |s| s.rows = journal.rows().to_vec())?;
                return if stopped { Ok(()) } else { Err("search_browser_lost") };
            }
            SessionEnd::NewSession(request) => {
                // The core waited the cooldown before asking (Python `cooldown_completed`): no further delay.
                if cancelled.load(Ordering::Acquire) {
                    return Ok(());
                }
                // A browser that opened the site ends a run of certificate failures.
                if SITE_REACHED.load(Ordering::Acquire) {
                    certificate_restarts = CertificateRestarts::default();
                }
                if !certificate_restarts.allow(&request, Instant::now()) {
                    return Err("site_certificate_untrusted");
                }
                if request.reason == crate::restart::BLOCK_RESTART {
                    current = crate::restart::browser_after_block(
                        &profile.browser, &current, other.as_deref(), carry.blocked_streak, timings.block_changes_browser(),
                    );
                }
                update(state, |s| {
                    s.page = None;
                    s.manual = false;
                    s.attention = false;
                    s.browser_pid = None;
                    s.paused = false;
                    s.deadline = None;
                })?;
            }
        }
    }
}
/// The browser of the current session showed a page of the site itself (not an error page or a page still loading).
static SITE_REACHED: AtomicBool = AtomicBool::new(false);
fn site_opened(kind: PageKind) -> bool {
    !matches!(
        kind,
        PageKind::Unreachable | PageKind::Loading | PageKind::Unknown | PageKind::AuthWait
            | PageKind::Blocked | PageKind::RateLimited | PageKind::ServerError | PageKind::Expired
    )
}
/// A browser that could not verify the site's certificate is replaced by a new one. When the new ones fail the same way
/// one after another, the certificate is not a passing failure of the browser (an untrusted certificate, a network
/// that intercepts HTTPS): the search stops and says so instead of starting browsers forever.
#[derive(Default)]
struct CertificateRestarts {
    count: u32,
    last: Option<Instant>,
}
impl CertificateRestarts {
    const MAX: u32 = 3;
    /// Restarts more than this far apart are not one run of failures.
    const WINDOW: Duration = Duration::from_secs(10 * 60);
    fn allow(&mut self, request: &crate::restart::RestartRequest, now: Instant) -> bool {
        if request.reason != crate::restart::CERTIFICATE_RESTART {
            return true;
        }
        let recent = self.last.is_some_and(|last| now.saturating_duration_since(last) < Self::WINDOW);
        self.count = if recent { self.count + 1 } else { 1 };
        self.last = Some(now);
        self.count <= Self::MAX
    }
}
/// The browser is gone (the person closed it, or the app quit it): nothing waits for the person any more.
fn clear_closed_browser(s: &mut SearchSnapshot) {
    s.attention = false;
    s.manual = false;
    s.browser_pid = None;
    // There is no page to show for a window that is gone.
    s.page = None;
}
#[allow(clippy::too_many_arguments)]
fn run_session(
    root: &Path,
    profile: ceh_core::profiles::ProfileDraft,
    // The session runs in another browser than the profile's own, after a block.
    changed_browser: bool,
    timings: &mut ceh_core::timings::AssistTimings,
    appointment_policy: &mut ceh_core::appointment_budget::AppointmentPolicy,
    receiver: &mpsc::Receiver<Message>,
    live: &mpsc::Receiver<LiveCommand>,
    notifications: &mut crate::notification_worker::LiveNotifications,
    shared_gate: &Mutex<Option<DispatchGate>>,
    cancelled: &AtomicBool,
    state: &Mutex<SearchSnapshot>,
    window: &tauri::WebviewWindow,
    sound: &Mutex<crate::sound::SoundPlayback>,
    close_browser: &AtomicBool,
    journal: &mut PageJournal,
    log: &mut Option<crate::journal_log::JournalLog>,
    carry: &mut ceh_core::flow::RecoveryCarry,
    failures: &mut crate::restart::ActionFailure,
) -> Result<SessionEnd, &'static str> {
    let engine = Engine::of(&profile.browser).ok_or("browser_unsupported")?;
    // One persistent browser profile per search profile, as in Python: cookies survive between runs and
    // "reset session" deletes it.
    let family = engine.family();
    // A reason noted by an earlier start must not leak into the report of this one.
    let _ = crate::startup_report::take_start_failure();
    let _ = ceh_browser::firefox::take_start_detail();
    // The report written after a failed start names the browser and the reason (a fixed code, never user data).
    let failed = |error: ceh_browser::firefox::FirefoxError, code: &'static str| {
        crate::startup_report::note_start_failure(family, error.code());
        code
    };
    let lease = ProfileLease::persistent_kind(root, &profile.id, engine.kind()).map_err(|error| match error {
        // The previous search's browser is still open (kept for the person, or its window just closed).
        ceh_browser::firefox::FirefoxError::ProfileBusy => failed(error, "browser_profile_busy"),
        _ => failed(error, "browser_profile_unavailable"),
    })?;
    let mut browser = match engine {
        Engine::Firefox => {
            let installation = FirefoxInstallation::discover().map_err(|error| failed(error, "firefox_not_installed"))?;
            OwnedFirefox::start(&installation, lease, false, cancelled).map_err(|error| {
                if error == ceh_browser::firefox::FirefoxError::CertificateCache {
                    failed(error, "browser_certificate_cache_failed")
                } else {
                    failed(error, "browser_start_failed")
                }
            })?
        }
        Engine::Chromium(kind) => {
            let installation = ceh_browser::chromium::ChromiumInstallation::discover(kind).map_err(|error| failed(error, "browser_not_installed"))?;
            OwnedFirefox::start_chromium(&installation, lease, cancelled).map_err(|error| failed(error, "browser_start_failed"))?
        }
    };
    // Every session opens its window at its own size and place: a window that is always the same is one more thing
    // a banned session can be recognised by. The window stays as it opened when this does not work.
    let _ = browser.arrange_window([unit_sample(), unit_sample(), unit_sample(), unit_sample()]);
    update(state, |s| {
        s.browser_pid = browser.process_id();
        // After a block the session may run in the other browser: /menu names the one that is open.
        s.browser = Some(profile.browser.clone());
        s.warning = (browser.certificate_cache() == ceh_browser::firefox::CertificateCache::Deferred)
            .then_some("browser_certificate_cache_deferred")
            .or(changed_browser.then_some("browser_changed_after_block"));
    })?;
    // Any unexpected return preserves the current browser, including a possible booking.
    let result = run_owned(
        root,
        &profile,
        timings,
        appointment_policy,
        receiver,
        live,
        notifications,
        shared_gate,
        cancelled,
        state,
        window,
        sound,
        &mut browser,
        journal,
        log,
        carry,
        failures,
    );
    let result = crate::closed_window_stop(result, SessionEnd::BrowserLost, || browser.page_open());
    // Window closing during an automatic search closes the app's own browser; anything else (a stop, an
    // error, a booking handed over) keeps it open for the person.
    // A page the person closed leaves nothing to preserve: quit the browser so its profile is free again.
    let restart = match &result {
        Ok(SessionEnd::NewSession(request)) => Some(request.clone()),
        _ => None,
    };
    let closed = if restart.is_some() {
        // A new session replaces this browser: close it (the core never restarts while the person owns it).
        browser.stop().is_ok()
    } else {
        (close_browser.load(Ordering::Acquire) && browser.stop().is_ok()) || browser.quit_if_page_gone()
    };
    if closed {
        let _ = update(state, clear_closed_browser);
    } else {
        browser.handoff();
    }
    if let Some(request) = &restart {
        drop(browser);
        if request.clear_profile {
            // Python `reset_browser_profile`: a blocked session's cookies are what the site holds against it.
            let _ = ProfileLease::reset_persistent_kind(root, &profile.id, engine.kind());
        }
    }
    if let Ok(mut player) = sound.lock() {
        let _ = player.stop();
    }
    result
}
#[allow(clippy::too_many_arguments)]
fn run_owned(
    root: &Path,
    profile: &ceh_core::profiles::ProfileDraft,
    timings: &mut ceh_core::timings::AssistTimings,
    appointment_policy: &mut ceh_core::appointment_budget::AppointmentPolicy,
    receiver: &mpsc::Receiver<Message>,
    live: &mpsc::Receiver<LiveCommand>,
    notifications: &mut crate::notification_worker::LiveNotifications,
    shared_gate: &Mutex<Option<DispatchGate>>,
    cancelled: &AtomicBool,
    state: &Mutex<SearchSnapshot>,
    window: &tauri::WebviewWindow,
    sound: &Mutex<crate::sound::SoundPlayback>,
    browser: &mut OwnedFirefox,
    journal: &mut PageJournal,
    log: &mut Option<crate::journal_log::JournalLog>,
    carry: &mut ceh_core::flow::RecoveryCarry,
    failures: &mut crate::restart::ActionFailure,
) -> Result<SessionEnd, &'static str> {
    // Saved profile changes and budget commands replace these during the run.

    let session =
        SessionId::new(uuid::Uuid::new_v4().to_string()).map_err(|_| "search_unavailable")?;
    let mut gate = DispatchGate::new(session.clone());
    *shared_gate.lock().map_err(|_| "search_unavailable")? = Some(gate.clone());
    let samples = ceh_browser::session_driver::SessionSamples{first_bootstrap:unit_sample(),second_bootstrap:unit_sample(),reload:unit_sample(),contact_typing:unit_sample(),typing:unit_sample()};
    let mut driver = SessionDriver::with_samples(
        browser.context(),
        session.clone(),
        profile.clone(),
        timings.clone(),
        gate.clone(),
        samples,
    )
    .map_err(|_| "profile_invalid")?;
    driver.apply_recovery_carry(carry.clone());
    let database = root.join("data/profile-statistics.sqlite3");
    std::fs::create_dir_all(root.join("data")).map_err(|_| "statistics_unavailable")?;
    ceh_store::migrate::migrate_paths(
        &ceh_store::migrate::MigrationOptions {
            database: database.clone(),
            legacy_json: None,
            backup_directory: root.join("data/backups"),
        },
        wall()?,
    )
    .map_err(|_| "statistics_unavailable")?;
    let mut db = rusqlite::Connection::open(database).map_err(|_| "statistics_unavailable")?;
    db.busy_timeout(Duration::from_secs(2))
        .map_err(|_| "statistics_unavailable")?;
    // When the journal (WAL) is reset it is cut back to this size instead of keeping the largest size it ever had.
    db.execute_batch("PRAGMA journal_size_limit=67108864")
        .map_err(|_| "statistics_unavailable")?;
    let mut budget_store = ceh_store::appointment_budget::BudgetStore::open(&root.join("data"), profile)
        .map_err(|_| "appointment_budget_unavailable")?;
    let mut budget = budget_store.load().map_err(|_| "appointment_budget_unavailable")?;
    let mut copied_budget_identity = None;
    let mut initial_budget_store = None;
    // Round state of the budget: banners, offices, awaited request result and the one-time hot retry.
    let mut observer = ceh_core::budget_observer::BudgetObserver::default();
    let clock = Instant::now();
    let mono = || clock.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let mut stats = LiveStatistics::start(
        &mut db,
        EventScope {
            profile: ProfileId::new(&profile.id).map_err(|_| "profile_invalid")?,
            session: session.clone(),
        },
        &json!({"procedure":profile.procedure,"province":profile.province,"browser":"firefox"}),
        wall()?,
        mono(),
    )
    .map_err(|_| "statistics_unavailable")?;
    journal
        .event(JournalEvent::Start, None, None, false, wall()?)
        .map_err(|_| "search_unavailable")?;
    // Developer only: the developer window (or `CEH_LEARNING=<directory>`) records the structure of every page, whatever
    // the control mode. Turned on and off while the search runs: each pass compares the wanted folder with the current one.
    let mut learning_root = crate::learning_recorder::requested();
    let mut learning = learning_root.as_deref().and_then(|root| crate::learning_recorder::LearningRecorder::start(root, profile));
    let mut presenter = crate::session_presentation::SessionPresentation::new(session.clone(), (timings.alert_seconds()*1000.).ceil() as u64);
    let mut certificate_clicked: Option<u64> = None;
    let mut certificate_rung = false;
    // The participation mark below came from a page that changed under an action, not from the flow.
    let mut stale_attention = false;
    let mut sequence = 0u64;
    let context = browser.context().to_owned();
    if cancelled.load(Ordering::Acquire) {
        stats
            .finish(&mut db, wall()?, mono(), "stopped")
            .map_err(|_| "statistics_unavailable")?;
        return Ok(SessionEnd::Finished);
    }
    let header = {
        use ceh_core::timings::TimingKind;
        let ms = |kind, unit: f64| timings.sample(kind, unit).map(|s| (s * 1000.0).round() as u64).unwrap_or(0);
        let range = timings.action_delay_seconds();
        crate::session_timeline::SessionHeader {
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                firefox_version: match Engine::of(&profile.browser).unwrap_or(Engine::Firefox) {
                    Engine::Firefox => FirefoxInstallation::discover().map(|i| i.version().to_owned()).unwrap_or_default(),
                    Engine::Chromium(kind) => ceh_browser::chromium::ChromiumInstallation::discover(kind).map(|i| format!("{kind:?} {}", i.version())).unwrap_or_default(),
                },
                os: std::env::consts::OS.to_owned(),
                profile_persistent: true,
                profile_age_days: profile_age_days(root, &profile.id, &profile.browser),
                certificate_cache: format!("{:?}", browser.certificate_cache()).to_lowercase(),
                action_delay_ms: [(range[0] * 1000.0).round() as u64, (range[1] * 1000.0).round() as u64],
                first_bootstrap_ms: ms(TimingKind::Bootstrap, samples.first_bootstrap),
                // Typing samples are already milliseconds; bootstrap is seconds.
                typing_ms: timings.sample(TimingKind::Typing, samples.typing).map(|v| v.round() as u64).unwrap_or(0),
                contact_typing_ms: timings.sample(TimingKind::ContactTyping, samples.contact_typing).map(|v| v.round() as u64).unwrap_or(0),
                webdriver_mode: browser.webdriver_mode().name().to_owned(),
                webdriver_fallback: browser.webdriver_fallback().map(|f| f.name().to_owned()),
        }
    };
    let mut diagnostics = crate::search_diagnostics::SearchDiagnostics::new(
        root, session.as_str().to_owned(), profile, header,
    );
    let initial_preferences = ceh_store::profiles::read_profiles(&root.join("tasks.yml"), crate::catalog(), crate::system_language()).ok();
    diagnostics.set_enabled(initial_preferences.as_ref().is_some_and(|bundle| bundle.preferences.diagnostics),
        browser.connection(), &mut driver, &context);
    // Only the new owned about:blank context receives this initial GET.
    let navigated = browser.connection().call("browsingContext.navigate",json!({"context":context,"url":"https://icp.administracionelectronica.gob.es/icpplus/index.html","wait":"none"}));
    let site_down = navigated.is_err() && {
        let deferred = browser.certificate_cache() == ceh_browser::firefox::CertificateCache::Deferred;
        crate::site_did_not_open(crate::navigation_failure_settled(deferred, crate::CLOSING_WINDOW_LOOKS, || browser.page_open(), || crate::closing_window_pause(cancelled)).filter(|_| !cancelled.load(Ordering::Acquire)))
    };
    // A site that did not open leaves the browser's error page in the window: the flow recognizes it and tries again
    // after the profile's wait, instead of the search ending here.
    if navigated.is_err() && !site_down {
        let deferred = browser.certificate_cache() == ceh_browser::firefox::CertificateCache::Deferred;
        return match crate::navigation_failure_settled(deferred, crate::CLOSING_WINDOW_LOOKS, || browser.page_open(), || crate::closing_window_pause(cancelled)).filter(|_| !cancelled.load(Ordering::Acquire)) {
            None => {
                let stopped = cancelled.load(Ordering::Acquire);
                stats.finish(&mut db, wall()?, mono(), if stopped { "stopped" } else { "error" })
                    .map_err(|_| "statistics_unavailable")?;
                Ok(if stopped { SessionEnd::Finished } else { SessionEnd::BrowserLost })
            }
            Some(error) => Err(error),
        };
    }
    let result = (|| {
        let mut wait = false;
        let mut pending_report = crate::session_report::PendingReport::default();
        let mut manual = false;
        // How long the search has waited on this page for a person (the "help" notification asks after a minute).
        let mut office_selection = notifications.office_selection();
        let mut clave_prompt = None;
        let mut clave_document = None;
        let mut hold_watch = crate::notification_worker::HoldWatch::default();
        let mut unresponsive = crate::notification_worker::UnresponsiveWatch::default();
        // Each silence is its own notification: a second one after a pause is sent, not taken for a repeat.
        let mut silences = 0u64;
        // A call about a silent page that a pause ended: it is silenced at the next read of the page.
        let mut unresponsive_ended = false;
        let mut operation = 0u64;
        let mut read_failures = 0u32;
        let mut retry_at = Instant::now();
        let mut preferences_at = Instant::now() - Duration::from_secs(3);
        let mut sound_enabled = false;
        // Held while the search runs (the setting is read with the others at the top of each pass); released when the
        // search ends.
        let mut keep_awake: Option<crate::keep_awake::KeepAwake> = None;
        let mut page_checked = Instant::now();
        // The page the person has already been given time to read: the first action on a new one waits to read it.
        let mut read_document: Option<String> = None;
        // When the cursor next stirs while the page is only waited on.
        let mut idle_at = Instant::now() + Duration::from_secs(3);
        // A person's own input while the app only waits: a scroll stills the cursor for a minute, typing or a
        // click pauses the search. `person_watched` is false until the current wait has been looked at once.
        let mut person_watched = false;
        let mut person_at = Instant::now();
        // A cita handed over calls the person by sound until they are at the page: `handoff_watched` is false until
        // their input on it has been looked at once since the call or the app's own last input, and `person_seen`
        // keeps their input found just before such an app input.
        let mut handoff_watched = false;
        let mut person_seen = false;
        let mut still_until = Instant::now();
        // The page the search last saw, and the document of an action the browser did not complete: when the page is
        // read again and is still that document, the search starts a new pass (Python `recover_timeout`).
        let mut last_kind: Option<PageKind> = None;
        let mut failed_action: Option<ceh_core::model::DocumentId> = None;
        // A fresh flow from the entry page in the same window and profile (Python: a new `AssistRunner`).
        macro_rules! new_pass {
            () => {{
                office_selection.clear();
                *carry = driver.recovery_carry();
                gate = DispatchGate::new(session.clone());
                *shared_gate.lock().map_err(|_| "search_unavailable")? = Some(gate.clone());
                driver = SessionDriver::with_samples(
                    browser.context(),
                    session.clone(),
                    profile.clone(),
                    timings.clone(),
                    gate.clone(),
                    ceh_browser::session_driver::SessionSamples {
                        first_bootstrap: unit_sample(),
                        second_bootstrap: unit_sample(),
                        reload: unit_sample(),
                        contact_typing: unit_sample(),
                        typing: unit_sample(),
                    },
                )
                .map_err(|_| "profile_invalid")?;
                driver.apply_recovery_carry(carry.clone());
                diagnostics.rebind(&mut driver);
                // The new gate starts a new control authority; the presenter follows it.
                presenter = crate::session_presentation::SessionPresentation::new(session.clone(), (timings.alert_seconds()*1000.).ceil() as u64);
                // A rejected navigation with the window still there means the site did not open: the browser's
                // error page is in the window and the flow tries again after the profile's wait.
                if browser
                    .connection()
                    .call("browsingContext.navigate", json!({"context":context,"url":ceh_browser::recovery_navigation::ENTRY_URL,"wait":"none"}))
                    .is_err()
                    && !browser.page_open()
                {
                    return Ok(SessionEnd::BrowserLost);
                }
                wait = false;
                retry_at = Instant::now();
                update(state, |s| s.deadline = None)?;
            }};
        }
        // An action or a page read the browser did not complete. Python read the page again and went on, or started a
        // new pass; the search used to stop here. `$document`: the page the action was for, when there was one.
        macro_rules! recover_failure {
            ($code:expr, $document:expr) => {{
                // Why the connection broke, with the commands up to the break, before the browser may be replaced.
                if !browser.connection().available() {
                    let cause = browser.connection().failure();
                    diagnostics.connection_lost(root, cause, browser.connection(), &mut driver);
                }
                match failures.decide(browser.connection().available(), last_kind, Instant::now()) {
                    crate::restart::FailureStep::Stop => return Err($code),
                    crate::restart::FailureStep::NewBrowser => {
                        // If the tab is gone, stop with an explicit reason.
                        return match crate::closed_window_stop_settled(Err($code), SessionEnd::BrowserLost, crate::CLOSING_WINDOW_LOOKS, || browser.page_open(), || crate::closing_window_pause(cancelled)) {
                            Ok(end) => Ok(end),
                            Err(_) if cancelled.load(Ordering::Acquire) => Ok(SessionEnd::Finished),
                            Err(_) => {
                                *carry = driver.recovery_carry();
                                journal.event(JournalEvent::FlowRestart, None, None, false, wall()?).map_err(|_| "search_unavailable")?;
                                Ok(SessionEnd::NewSession(crate::restart::RestartRequest {
                                    reason: crate::restart::CONNECTION_RESTART,
                                    clear_profile: false,
                                    reopen: true,
                                }))
                            }
                        };
                    }
                    crate::restart::FailureStep::NewPass => {
                        let document: Option<ceh_core::model::DocumentId> = $document;
                        if document.is_none() {
                            journal.event(JournalEvent::FlowRestart, None, None, false, wall()?).map_err(|_| "search_unavailable")?;
                            new_pass!();
                            continue;
                        }
                        // Give a late navigation time to land before the page is read again (Python `post_timeout`).
                        failed_action = document;
                        let delay = (timings.post_timeout_seconds() * 1000.0).round() as u64;
                        retry_at = Instant::now() + Duration::from_millis(delay);
                        let deadline = wall()?.saturating_add(delay as i64);
                        update(state, |s| s.deadline = Some(deadline))?;
                        continue;
                    }
                }
            }};
        }
        loop {
            mark_worker_tick(state)?;
            // At the top of every pass, so a pending report is retried while paused or while nothing can be observed too.
            save_pending_report(root, state, &mut pending_report);
            // The recording is turned on or off from the developer window; picked up first, before any browser call of
            // this pass. During manual control the browser can produce more events than the passive reader needs.
            let wanted = crate::learning_recorder::requested();
            if wanted != learning_root {
                learning = wanted.as_deref().and_then(|root| crate::learning_recorder::LearningRecorder::start(root, profile));
                learning_root = wanted;
            }
            // The settings, at most every 3 s: at the top of every pass, so a page that never answers still gets them.
            if preferences_at.elapsed() >= Duration::from_secs(3) {
                if let Ok(bundle) = ceh_store::profiles::read_profiles(&root.join("tasks.yml"), crate::catalog(), crate::system_language()) {
                    sound_enabled = bundle.preferences.sound;
                    crate::keep_awake::KeepAwake::follow(&mut keep_awake, bundle.preferences.prevent_sleep);
                    diagnostics.set_enabled(bundle.preferences.diagnostics, browser.connection(), &mut driver, &context);
                }
                preferences_at = Instant::now();
            }
            browser.connection().set_drop_events_on_overflow(driver.control().mode() != ControlMode::Automatic);
            while let Ok(message) = receiver.try_recv() {
                match message.command {
                    Control::Stop => return Ok(SessionEnd::Finished),
                    Control::Pause => {
                        if driver.control().mode() != ControlMode::Manual {
                            // A second pause (the window and Telegram both asked) is not a new row in the journal.
                            let running = driver.control().mode() == ControlMode::Automatic;
                            apply_worker_control(&mut driver, &gate, &message, mono())?;
                            if running {
                                stats
                                    .set_phase(&mut db, "paused", wall()?, mono())
                                    .map_err(|_| "statistics_unavailable")?;
                                journal
                                    .event(JournalEvent::Pause, None, None, true, wall()?)
                                    .map_err(|_| "search_unavailable")?;
                            }
                        }
                    }
                    Control::Resume => {
                        if driver.control().mode() != ControlMode::Manual {
                            if browser.connection().event_gap() {
                                return Err("search_event_gap");
                            }
                            apply_worker_control(&mut driver, &gate, &message, mono())?;
                            // Keep passive events out of the automatic pass's command buffer.
                            diagnostics.flush_handoff_network(browser.connection(), &mut driver);
                            browser.connection().set_drop_events_on_overflow(false);
                            stats
                                .set_phase(&mut db, "working", wall()?, mono())
                                .map_err(|_| "statistics_unavailable")?;
                            journal
                                .event(JournalEvent::Resume, None, None, true, wall()?)
                                .map_err(|_| "search_unavailable")?;
                        }
                    }
                }
            }
            while let Ok(command) = live.try_recv() {
                match command {
                    LiveCommand::Budget(command) => {
                        // Try now is refused while the person owns the browser (booking handoff).
                        if manual && command == BudgetCommand::TryNow {
                            continue;
                        }
                        let now = crate::current_time()?;
                        if apply_budget_command(&mut budget, appointment_policy, command, now).is_ok() {
                            budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                        }
                    }
                    LiveCommand::Resume | LiveCommand::Booking(_) => {
                        let decline = match command {
                            LiveCommand::Booking(request) => Some(request),
                            _ => None,
                        };
                        if !manual || cancelled.load(Ordering::Acquire) {
                            continue;
                        }
                        if let Some(request) = &decline {
                            use ceh_services::notifications::BookingAction;
                            // The app's clicks and typing for Telegram are trusted input too: the person's own input
                            // before them is kept, and the watch starts over once they are done.
                            let app_input = matches!(request.action, BookingAction::Select(_)
                                | BookingAction::ReadCaptcha { .. } | BookingAction::FillCaptcha { .. });
                            if app_input && handoff_watched {
                                person_seen |= browser.connection().person_activity(&context, false)
                                    != ceh_browser::bidi::PersonActivity::None;
                            }
                            match &request.action {
                                BookingAction::Select(offer) => {
                                    let selected = driver.control().mode() == ControlMode::Manual
                                        && driver.select_booking_slot(
                                            browser.connection(), &context, &request.document, offer, request.expires,
                                            || !cancelled.load(Ordering::Acquire),
                                        );
                                    let _ = request.result.send(selected);
                                    // Saved after the answer: Telegram waits for it only a few seconds.
                                    diagnostics.booking_page(browser.connection(), &context, "slot_selected");
                                    let _ = browser.connection().person_activity(&context, true);
                                    handoff_watched = true;
                                    continue;
                                }
                                BookingAction::ReadConfirmation(response) => {
                                    let number = ceh_browser::session_driver::SessionDriver::booking_confirmation(
                                        browser.connection(), &context, request.expires,
                                    );
                                    if number.is_some() {
                                        diagnostics.telegram_booking_stage("icp_confirmation_observed", Instant::now());
                                    }
                                    let _ = response.try_send(number);
                                    continue;
                                }
                                BookingAction::ReadCaptcha { target, response } => {
                                    let image = (driver.control().mode() == ControlMode::Manual)
                                        .then(|| driver.booking_captcha(browser.connection(), &request.document, target, request.expires))
                                        .flatten();
                                    let read = image.is_some();
                                    let _ = response.try_send(image);
                                    // A calendar page's CAPTCHA is read on its own, before the person asked for
                                    // anything: no page capture then. A chosen slot's is read at the person's press.
                                    let calendar = matches!(target, ceh_core::booking::BookingTarget::Day(_));
                                    if !calendar {
                                        diagnostics.booking_page(browser.connection(), &context, "captcha_read");
                                    }
                                    if read && calendar
                                        && driver.approach_captcha_field(browser.connection(), &context, &request.document, request.expires)
                                    {
                                        diagnostics.telegram_booking_stage("captcha_field_approached", Instant::now());
                                    }
                                    let _ = browser.connection().person_activity(&context, true);
                                    handoff_watched = true;
                                    continue;
                                }
                                BookingAction::FillCaptcha { target, image, code, handoff, chosen } => {
                                    use ceh_browser::session_driver::BookingSubmit;
                                    let started = Instant::now();
                                    diagnostics.telegram_booking_stage("reply_received", started);
                                    let outcome = if driver.control().mode() == ControlMode::Manual {
                                        driver.submit_booking_captcha(browser.connection(), &context, &request.document,
                                            target, image, code, request.expires, || !cancelled.load(Ordering::Acquire),
                                            |stage| diagnostics.telegram_booking_stage(stage, started),
                                            |picked| { let _ = chosen.try_send(picked.map(|(offer, free)| (offer.clone(), free)).map_err(str::to_owned)); })
                                    } else {
                                        BookingSubmit::Failed
                                    };
                                    let applied = outcome == BookingSubmit::Applied;
                                    if let BookingSubmit::Unclicked(button) = outcome {
                                        diagnostics.telegram_booking_stage("handed_to_person", started);
                                        let _ = handoff.try_send(button);
                                    } else if !applied && outcome != BookingSubmit::DayEmpty {
                                        diagnostics.telegram_booking_stage("submission_unconfirmed", started);
                                    }
                                    let _ = request.result.send(applied);
                                    diagnostics.booking_page(browser.connection(), &context, "after_code");
                                    let _ = browser.connection().person_activity(&context, true);
                                    handoff_watched = true;
                                    continue;
                                }
                                BookingAction::ReadRecovery(response) => {
                                    let started = Instant::now();
                                    let state = driver.booking_recovery(browser.connection(), request.expires);
                                    if let Some(page) = &state {
                                        use ceh_core::booking::BookingRecoveryStatus;
                                        let stage = match page.status {
                                            BookingRecoveryStatus::Blocked => "request_rejected",
                                            BookingRecoveryStatus::Expired => "session_expired",
                                            BookingRecoveryStatus::Unavailable => "slot_unavailable",
                                            BookingRecoveryStatus::CaptchaRefreshed { rejected: true, .. } => "captcha_rejected",
                                            BookingRecoveryStatus::CaptchaRefreshed { .. } => "booking_page_observed",
                                        };
                                        diagnostics.telegram_booking_stage(stage, started);
                                    }
                                    let _ = response.try_send(state);
                                    diagnostics.booking_page(browser.connection(), &context, "recovery");
                                    continue;
                                }
                                BookingAction::Decline | BookingAction::Restart => {}
                            }
                        }
                        if browser.connection().event_gap() {
                            return Err("search_event_gap");
                        }
                        // Take the same browser back with a new control session; cookies and the site session stay.
                        // A second request finds `manual` already false and is dropped.
                        if browser.resume_automation().is_ok() {
                            if let Some(request) = &decline {
                                let accepted = Instant::now() < request.expires && match request.action {
                                    ceh_services::notifications::BookingAction::Restart => driver
                                        .booking_recovery(browser.connection(), request.expires)
                                        .is_some_and(|page| page.document == request.document && match page.status {
                                            ceh_core::booking::BookingRecoveryStatus::Blocked => false,
                                            ceh_core::booking::BookingRecoveryStatus::Expired |
                                            ceh_core::booking::BookingRecoveryStatus::Unavailable => true,
                                            ceh_core::booking::BookingRecoveryStatus::CaptchaRefreshed { details, .. } => details.offers.is_empty(),
                                        }),
                                    _ => driver.booking_document_is_current(browser.connection(), &request.document),
                                };
                                if !accepted || Instant::now() >= request.expires || cancelled.load(Ordering::Acquire) {
                                    browser.handoff();
                                    let _ = request.result.try_send(false);
                                    continue;
                                }
                            }
                            // The app drives again from here: no event may be dropped any more.
                            browser.connection().set_drop_events_on_overflow(false);
                            // Navigate first: if the original tab is gone the person keeps the browser.
                            let navigated = browser.connection().call(
                                "browsingContext.navigate",
                                json!({"context": context, "url": "https://icp.administracionelectronica.gob.es/icpplus/index.html",
                                       "wait": if decline.is_some() { "interactive" } else { "none" }}),
                            );
                            if navigated.is_err() || (decline.is_some()
                                && !driver.booking_search_resumed(browser.connection()))
                            {
                                browser.handoff();
                                if let Some(request) = &decline {
                                    let _ = request.result.try_send(false);
                                }
                            } else {
                                let next = SessionId::new(uuid::Uuid::new_v4().to_string()).map_err(|_| "search_unavailable")?;
                                gate = DispatchGate::new(next.clone());
                                *shared_gate.lock().map_err(|_| "search_unavailable")? = Some(gate.clone());
                                driver = SessionDriver::with_samples(
                                    &context,
                                    next.clone(),
                                    profile.clone(),
                                    timings.clone(),
                                    gate.clone(),
                                    ceh_browser::session_driver::SessionSamples {
                                        first_bootstrap: unit_sample(),
                                        second_bootstrap: unit_sample(),
                                        reload: unit_sample(),
                                        contact_typing: unit_sample(),
                                        typing: unit_sample(),
                                    },
                                )
                                .map_err(|_| "profile_invalid")?;
                                presenter = crate::session_presentation::SessionPresentation::new(next, (timings.alert_seconds()*1000.).ceil() as u64);
                                manual = false;
                                wait = false;
                                read_failures = 0;
                                retry_at = Instant::now();
                                observer = ceh_core::budget_observer::BudgetObserver::default();
                                update(state, |s| {
                                    s.manual = false;
                                    s.attention = false;
                                    s.page = None;
                                    s.deadline = None;
                                })?;
                                stats
                                    .set_phase(&mut db, "working", wall()?, mono())
                                    .map_err(|_| "statistics_unavailable")?;
                                journal
                                    .event(JournalEvent::Resume, None, None, true, wall()?)
                                    .map_err(|_| "search_unavailable")?;
                                if let Some(request) = decline {
                                    let _ = request.result.send(true);
                                }
                            }
                        }
                    }
                    LiveCommand::FreshPass => {
                        if !manual {
                            driver.request_fresh_pass();
                        }
                    }
                    LiveCommand::ManualRestart => {
                        if !manual {
                            return Ok(SessionEnd::NewSession(crate::restart::RestartRequest {
                                reason: "ручной перезапуск",
                                clear_profile: true,
                                reopen: true,
                            }));
                        }
                    }
                    LiveCommand::Timings(next) => {
                        let samples = ceh_browser::session_driver::SessionSamples {
                            first_bootstrap: unit_sample(),
                            second_bootstrap: unit_sample(),
                            reload: unit_sample(),
                            contact_typing: unit_sample(),
                                        typing: unit_sample(),
                        };
                        let mut next = next;
                        // What the app found at the start stays: saving the profile does not install a browser.
                        next.set_other_browser(timings.other_browser());
                        if driver.apply_timings((*next).clone(), samples).is_ok() {
                            presenter.set_alert_interval((next.alert_seconds()*1000.).ceil() as u64);
                            *timings = *next;
                        }
                    }
                }
            }
            if cancelled.load(Ordering::Acquire) {
                return Ok(SessionEnd::Finished);
            }
            // While the app does not drive the page (handed over or paused) nothing else notices that the
            // person closed the browser: the search ends then, and Start returns (Python: the worker
            // finishes when its page is closed).
            let paused_now = driver.control().mode() == ControlMode::Paused;
            browser.connection().preserve_dialogs(manual || paused_now);
            browser.connection().set_drop_events_on_overflow(manual || paused_now);
            if (manual || paused_now) && page_checked.elapsed() >= Duration::from_secs(2) {
                page_checked = Instant::now();
                if !browser.page_open() {
                    // A browser handed over for the cita is the person's: closing it after booking by hand is a
                    // normal end, not an error to report. Closed while paused, it is still reported.
                    return Ok(if manual { SessionEnd::Finished } else { SessionEnd::BrowserLost });
                }
            }
            publish_budget(state, &mut budget, crate::current_time()?, appointment_policy, observer.hot_retry())?;
            let paused = driver.control().mode() == ControlMode::Paused;
            if paused || manual {
                office_selection.clear();
            }
            if paused {
                // A pause ends the hold being timed: after it the one-minute count starts again.
                hold_watch = crate::notification_worker::HoldWatch::default();
                // So does it end a silence of the page: time spent paused is not the page's silence.
                unresponsive_ended |= unresponsive.answered();
            }
            let waiting = !paused && !manual && (wait || Instant::now() < retry_at);
            if !waiting {
                person_watched = false;
            } else if Instant::now() >= person_at {
                person_at = Instant::now() + Duration::from_millis(700);
                match browser.connection().person_activity(&context, !person_watched) {
                    ceh_browser::bidi::PersonActivity::Acts => {
                        // The page is the person's now: nothing of the app's may move or type on it.
                        driver.pause(mono()).map_err(|_| "search_control_failed")?;
                        stats.set_phase(&mut db, "paused", wall()?, mono()).map_err(|_| "statistics_unavailable")?;
                        journal.event(JournalEvent::PersonPause, None, None, true, wall()?).map_err(|_| "search_unavailable")?;
                        // The copied report says what paused the search: the event and the element's tag only.
                        crate::app_events::record(root, "person_pause", serde_json::json!({"cause": browser.connection().person_cause()}));
                        person_watched = false;
                        continue;
                    }
                    ceh_browser::bidi::PersonActivity::Looks => still_until = Instant::now() + Duration::from_secs(60),
                    ceh_browser::bidi::PersonActivity::None => {}
                }
                person_watched = true;
            }
            // The person's first click, key or scroll on a handed-over page says they are there: the call stops.
            if !manual || !presenter.calling() {
                handoff_watched = false;
                person_seen = false;
            } else if Instant::now() >= person_at || person_seen {
                person_at = Instant::now() + Duration::from_millis(700);
                let seen = browser.connection().person_activity(&context, !handoff_watched);
                handoff_watched = true;
                if std::mem::take(&mut person_seen) || seen != ceh_browser::bidi::PersonActivity::None {
                    sequence = sequence.checked_add(1).ok_or("search_unavailable")?;
                    if let Ok(change) = presenter.update(
                        &driver.control(), sequence, mono(),
                        crate::session_presentation::PresentationFrame {
                            active: true, browser_retained: true, sound_enabled, ..Default::default()
                        },
                        &[FlowEffect::Silence],
                    ) && let Ok(mut player) = sound.lock()
                    {
                        let _ = crate::session_presentation::apply_native(window, root, &mut player, change, Some(&mut presenter));
                    }
                }
            }
            if waiting && Instant::now() >= idle_at && Instant::now() >= still_until {
                let seed = u64::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..8].try_into().map_err(|_| "search_unavailable")?);
                idle_at = Instant::now() + Duration::from_millis(driver.idle_motion(browser.connection(), &context, seed).unwrap_or(4000));
            }
            let mut effects = Vec::new();
            let mut action_delay_ms: Option<u64> = None;
            if !paused && !manual && Instant::now() < retry_at {
                stats
                    .heartbeat(&mut db, wall()?, mono())
                    .map_err(|_| "statistics_unavailable")?;
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            if !paused && !manual {
                let budget_now = crate::current_time()?;
                let ready = budget.next_submission(budget_now, appointment_policy, observer.hot_retry());
                let delay = (ready - budget_now).num_milliseconds().max(0) as u64;
                use ceh_core::appointment_budget::ApplicantAfterBanner;
                let mode = appointment_policy.applicant_after_banner;
                let confirm = mode.map_or(appointment_policy.confirm_new_round, |mode| mode == ApplicantAfterBanner::Restart);
                driver.set_appointment_schedule(mono().saturating_add(delay), confirm);
                driver.set_banner_reload_delay((mode == Some(ApplicantAfterBanner::Reload))
                    .then_some(appointment_policy.applicant_banner_delay_seconds));
                driver.sample_waits(unit_sample(), unit_sample()).map_err(|_| "profile_invalid")?;
                let step = match driver.plan(browser.connection(), mono()) {
                    Ok(step) => {
                        read_failures = 0;
                        // The page answers again: the call about a silent page ends here, unless the certificate
                        // reminder still calls for the certificate window on the same sign-in page.
                        let answered = unresponsive.answered() | std::mem::take(&mut unresponsive_ended);
                        let certificate_waits = certificate_rung && step.update().observation.kind == PageKind::AuthWait;
                        if answered && !certificate_waits {
                            update(state, |s| s.attention = false)?;
                            sequence = sequence.checked_add(1).ok_or("search_unavailable")?;
                            if let Ok(change) = presenter.update(
                                &driver.control(), sequence, mono(),
                                crate::session_presentation::PresentationFrame { active: true, sound_enabled, ..Default::default() },
                                &[FlowEffect::Silence],
                            ) && let Ok(mut player) = sound.lock()
                            {
                                let _ = crate::session_presentation::apply_native(window, root, &mut player, change, Some(&mut presenter));
                            }
                        }
                        if step.update().observation.kind != PageKind::AuthWait {
                            certificate_clicked = None;
                        }
                        step
                    }
                    // A page that changed while it was read is read again too.
                    Err(ceh_browser::BrowserError::NoObservation | ceh_browser::BrowserError::StaleDocument)
                        if browser.connection().available() =>
                    {
                        // The office choice stays open: the next read of the same page keeps it, another page drops it.
                        // No action has been planned: a destroyed navigation realm can be read again.
                        stats
                            .set_phase(&mut db, "unobserved", wall()?, mono())
                            .map_err(|_| "statistics_unavailable")?;
                        read_failures = read_failures.saturating_add(1);
                        // A page that has not answered for a minute: most often a browser window waits for the person
                        // (a certificate choice, a sign-in, a site message). Call them once, by sound and Telegram.
                        if let Some(seconds) = unresponsive.failed(mono()) {
                            silences = silences.saturating_add(1);
                            update(state, |s| s.attention = true)?;
                            sequence = sequence.checked_add(1).ok_or("search_unavailable")?;
                            if let Ok(change) = presenter.update(
                                &driver.control(), sequence, mono(),
                                crate::session_presentation::PresentationFrame { active: true, sound_enabled, ..Default::default() },
                                &[FlowEffect::Alert],
                            ) && let Ok(mut player) = sound.lock()
                            {
                                let _ = crate::session_presentation::apply_native(window, root, &mut player, change, Some(&mut presenter));
                            }
                            notifications.observe(ceh_services::notifications::NotificationStateInput {
                                document: Some(format!("page_unresponsive:{silences}")),
                                page: PageKind::Unknown,
                                attention: true,
                                stuck_seconds: Some(seconds),
                                hold_reason: Some("page_unresponsive".into()),
                                ..Default::default()
                            });
                        }
                        if crate::certificate_reminder_due(certificate_clicked, certificate_rung, mono()) {
                            certificate_rung = true;
                            update(state, |s| s.attention = true)?;
                            sequence = sequence.checked_add(1).ok_or("search_unavailable")?;
                            if let Ok(change) = presenter.update(
                                &driver.control(),
                                sequence,
                                mono(),
                                crate::session_presentation::PresentationFrame {
                                    active: true,
                                    browser_retained: manual,
                                    sound_enabled,
                                    repeat_alert: false,
                                    ..Default::default()
                                },
                                &[FlowEffect::Alert],
                            ) && let Ok(mut player) = sound.lock()
                            {
                                let _ = crate::session_presentation::apply_native(window, root, &mut player, change, Some(&mut presenter));
                            }
                        }
                        let delay = observation_retry_ms(read_failures);
                        retry_at = Instant::now() + Duration::from_millis(delay);
                        let deadline = wall()?.saturating_add(delay as i64);
                        update(state, |s| s.deadline = Some(deadline))?;
                        continue;
                    }
                    Err(_) => recover_failure!("browser_observation_failed", None),
                };
                let observed = &step.update().observation;
                if observed.kind == PageKind::AuthWait {
                    if clave_document.as_ref() != Some(&observed.document)
                        && let Some(prompt) = notifications.offer_clave(&step, browser.connection())
                    {
                        clave_prompt = Some(prompt);
                        clave_document = Some(observed.document.clone());
                    }
                } else if matches!(observed.kind, PageKind::Applicant | PageKind::ApplicantNoSlots)
                    && let Some(prompt) = clave_prompt.take()
                {
                    prompt.finish(true);
                }
                // The action before did not complete: still the same page, so it was not done and the flow starts
                // again from the entry page; another page means it went through after all and the flow goes on.
                if let Some(document) = failed_action.take() {
                    let seen = &step.update().observation;
                    if seen.document == document && !matches!(seen.kind, PageKind::Booking | PageKind::Captcha) {
                        drop(step);
                        journal.event(JournalEvent::FlowRestart, None, None, false, wall()?).map_err(|_| "search_unavailable")?;
                        new_pass!();
                        continue;
                    }
                }
                let before = step.update();
                if let Some((offer, index)) = office_selection.observe(before) {
                    driver.request_office_choice(offer, index);
                }
                last_kind = Some(before.observation.kind);
                diagnostics.observe(&step, browser.connection(), &mut driver);
                let at = wall()?;
                // Recorded before anything below that can fail, so the report of such a failure has the page.
                if crate::session_report::with(|recorder| {
                    recorder.page(&crate::session_timeline::madrid_text(Some(at)), &before.observation, &before.effects, &before.report)
                }) {
                    let reason = before.report["flow"]["hold_reason"].as_str().map(str::to_owned)
                        .or_else(|| (before.report["preparation"] == "hold").then(|| "preparation_hold".to_owned()))
                        .unwrap_or_else(|| "hold".to_owned());
                    pending_report.request_stop(&reason, "the search stopped and waits for a person");
                }
                if site_opened(before.observation.kind) {
                    SITE_REACHED.store(true, Ordering::Release);
                }
                if before.report["flow"]["hold_reason"] == "repeat_request_unsafe" {
                    update(state, |s| s.page = Some(before.observation.kind))?;
                    return Err("repeat_request_unsafe");
                }
                let now = mono();
                if before.control.mode() == ControlMode::Manual {
                    browser.handoff();
                    browser.connection().set_drop_events_on_overflow(true);
                    // The watch for the person starts with the handoff, before its call sounds.
                    let _ = browser.connection().person_activity(&context, true);
                    handoff_watched = true;
                    manual = true;
                }
                if before.preparing{stats.preparation_page(&mut db,&before.observation,ControlMode::Automatic,at,now)}else{stats.page(&mut db,&before.observation,&before.offices,ControlMode::Automatic,at,now)}.map_err(|_|"statistics_unavailable")?;
                journal
                    .observe(
                        before.observation.document.clone(),
                        before.observation.kind,
                        profile.applicant_no_slots_mode == "continue",
                        at,
                    )
                    .map_err(|_| "search_unavailable")?;
                {
                    let page = ceh_core::budget_observer::ObservedPage {
                        kind: before.observation.kind,
                        operation_code: before.observation.operation_code,
                    };
                    let mut changed = observer.observe(&page, &mut budget, budget_now, appointment_policy);
                    if before.observation.kind == PageKind::Office {
                        changed |= observer.offices_seen(&mut budget, budget_now, before.offices.clone());
                    }
                    if before.observation.kind == PageKind::Province {
                        observer.on_province();
                    }
                    if changed {
                        budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                    }
                }
                if !before.offices.is_empty() {
                    journal.offices(before.offices.clone(), None);
                }
                if before.observation.kind == PageKind::ServiceInfo && !before.observation.variant.is_empty() {
                    journal.lot(&before.observation.variant);
                    let lot = before.observation.variant.clone();
                    update(state, |s| s.lot = Some(lot))?;
                }
                if cfg!(debug_assertions)
                    && std::env::var("CEH_PREVIEW_FIREFOX").as_deref() == Ok("applicant")
                    && matches!(before.observation.kind, PageKind::Applicant | PageKind::ApplicantNoSlots)
                {
                    browser.handoff();
                    update(state, |s| s.page = Some(before.observation.kind))?;
                    return Ok(SessionEnd::Finished);
                }
                effects = before.effects.clone();
                let observed_kind = before.observation.kind;
                let deadline = effects
                    .iter()
                    .filter_map(|e| match e {
                        FlowEffect::WaitUntil(v) => {
                            Some(at + v.saturating_sub(now).min(i64::MAX as u64) as i64)
                        }
                        _ => None,
                    })
                    .min();
                if deadline.is_some() {
                    wait = true;
                } else if !effects.is_empty() {
                    wait = false;
                }
                let previous = state.lock().map_err(|_| "search_unavailable")?.clone();
                // A stalled step's mark outlives a change of page kind (a Loading read in between): only a step
                // that reaches the page clears it.
                let attention = attention_state(
                    previous.attention,
                    previous.page != Some(before.observation.kind),
                    manual,
                    &effects,
                ) || stale_attention;
                if effects.contains(&FlowEffect::Silence) {
                    update(state, |s| s.attention = false)?;
                }
                update(state, |s| {
                    s.page = Some(before.observation.kind);
                    s.manual = manual;
                    s.attention = attention;
                    if deadline.is_some() {
                        s.deadline = deadline;
                    } else if !wait {
                        s.deadline = None;
                    }
                })?;
                // Telegram's booking text waits for the public details (read right after the handoff below).
                let held = effects.contains(&FlowEffect::Hold) || before.report["flow"]["phase"] == "held";
                let stuck_seconds = hold_watch.update(before.observation.document.as_str(), held, mono());
                notifications.observe(ceh_services::notifications::NotificationStateInput {
                    document: Some(before.observation.document.as_str().to_owned()),
                    page: before.observation.kind,
                    attention,
                    booking_handoff: manual,
                    paused,
                    offices: before.offices.clone(),
                    booking_details_pending: manual,
                    stuck_seconds,
                    hold_reason: before.report["flow"]["hold_reason"].as_str().map(str::to_owned),
                    ..Default::default()
                });
                // UI/store/handoff already published before actions or optional public enrichment.
                if effects.iter().any(|e| {
                    matches!(
                        e,
                        FlowEffect::Prepare { .. }
                            | FlowEffect::Activate { .. }
                            | FlowEffect::EnterAuthentication { .. }
                            | FlowEffect::SelectCertificate { .. }
                            | FlowEffect::SelectClaveMethod { .. }
                            | FlowEffect::AcceptCookies { .. }
                    )
                }) {
                    // A hidden Firefox window (minimised, hidden, on another desktop) runs each pointer move about a
                    // second late: the click takes a short path and more time instead of stopping the search.
                    let hidden = browser.connection().cdp_target().is_none() && window_hidden(browser.connection(), &context);
                    browser.connection().set_page_hidden(hidden);
                    diagnostics.environment("before_action", browser.connection(), &context);
                    let bytes = uuid::Uuid::new_v4();
                    let sample = u64::from_le_bytes(
                        bytes.as_bytes()[..8]
                            .try_into()
                            .map_err(|_| "search_unavailable")?,
                    ) as f64
                        / u64::MAX as f64;
                    let pause = timings.sample(ceh_core::timings::TimingKind::Action,sample).map_err(|_|"profile_invalid")?;
                    let document = before.observation.document.as_str().to_owned();
                    let reading = if read_document.as_deref() == Some(document.as_str()) || only_cookie_banner(&effects) {
                        // A cookie banner is clicked as soon as it is seen; the page is read before its own step.
                        0.0
                    } else {
                        read_document = Some(document);
                        ceh_core::input::reading_pause_ms(u64::from_le_bytes(bytes.as_bytes()[8..16].try_into().map_err(|_| "search_unavailable")?), step.visible_words()) as f64 / 1000.0
                    };
                    let pause = pause + reading;
                    action_delay_ms = Some((pause * 1000.0).round() as u64);
                    let until = Instant::now() + Duration::from_secs_f64(pause);
                    while Instant::now() < until && !cancelled.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if cancelled.load(Ordering::Acquire) {
                        return Ok(SessionEnd::Finished);
                    }
                }
                let executing_since = Instant::now();
                let acted_document = before.observation.document.clone();
                let entering_auth = effects.iter().any(|effect| matches!(effect, FlowEffect::EnterAuthentication { .. }));
                let repeats_appointment = profile.no_slots_mode == "repeat" && effects.iter().any(|effect|
                    matches!(effect, FlowEffect::Reload { guard } if guard.expected_page == PageKind::RequestNoSlots));
                let request_action = if repeats_appointment { ActionKind::RequestReload } else { ActionKind::Request };
                let submits_appointment = repeats_appointment || effects.iter().any(|effect|
                    matches!(effect, FlowEffect::Activate { action: ActionKind::Request, .. }));
                let mut prior_budget = if submits_appointment {
                    let prior = (budget.clone(), observer.clone());
                    observer.request_sent(&mut budget, crate::current_time()?, appointment_policy);
                    budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                    Some(prior)
                } else {
                    None
                };
                if effects.iter().any(|e| matches!(e, FlowEffect::SelectCertificate { .. })) {
                    certificate_clicked = Some(mono());
                    certificate_rung = false;
                }
                let executed = driver.execute(browser.connection(), step);
                // A click of the step may have found the page hidden too (a recovery click): the next reads get the
                // usual time again either way.
                browser.connection().set_page_hidden(false);
                let after = match executed {
                    Ok(after) => after,
                    Err(ceh_browser::BrowserError::Paused) => {
                        // Nothing was sent: the counted attempt goes back.
                        if let Some((prior_budget, prior_observer)) = prior_budget.take() {
                            budget = prior_budget;
                            observer = prior_observer;
                            budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                        }
                        continue;
                    }
                    Err(
                        ceh_browser::BrowserError::StaleDocument
                        | ceh_browser::BrowserError::NoObservation,
                    ) if browser.connection().available() => {
                        let mut row = crate::session_timeline::step_error_row(&effects, action_delay_ms, executing_since.elapsed().as_millis() as u64, "stale_document");
                        if let Some(reason) = ceh_browser::take_stale_reason() {
                            row["detail"] = serde_json::json!(reason);
                        }
                        if let Some(reason) = ceh_browser::take_preparation_reason() {
                            row["entry_stopped"] = serde_json::json!(reason);
                        }
                        if let Some(reason) = ceh_browser::take_prepare_reason() {
                            row["selection_stopped"] = serde_json::json!(reason);
                        }
                        let reason = row["detail"].as_str().map(str::to_owned);
                        diagnostics.step(row);
                        if crate::session_report::with(|recorder| recorder.stale(&crate::session_timeline::madrid_text(None), reason.as_deref())) {
                            pending_report.request_stop("stale_document_repeated", "the page kept changing under the planned action");
                        }
                        if entering_auth {
                            recover_failure!("browser_auth_entry_changed", Some(acted_document));
                        }
                        // Do not replay this linear plan. Only a fresh observation may advance core.
                        if let Some((prior_budget, prior_observer)) = prior_budget.take() {
                            budget = prior_budget;
                            observer = prior_observer;
                            budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                        }
                        // The next read usually replans by itself, but a step that can no longer be retried (a cookie
                        // click refused twice, a certificate choice never sent) leaves the search waiting: show it.
                        // The next step that reaches the page clears the mark again.
                        update(state, |s| s.attention = true)?;
                        stale_attention = true;
                        std::thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                    Err(error) => {
                        // Which kind of error ended the action goes into the report as a fixed name.
                        let mut row = crate::session_timeline::step_error_row(&effects, action_delay_ms, executing_since.elapsed().as_millis() as u64, "browser_action_failed");
                        row["reason"] = serde_json::json!(error.code());
                        diagnostics.step(row);
                        // A click that never completed while the window was hidden says so instead of a generic failure.
                        if !browser.connection().available() && browser.connection().cdp_target().is_none() && window_hidden(browser.connection(), &context) {
                            return Err("browser_in_background");
                        }
                        // A request counted before the failed click stays counted: it may have gone.
                        recover_failure!("browser_action_failed", Some(acted_document));
                    }
                };
                let mut row = crate::session_timeline::step_row(
                    &effects,
                    action_delay_ms,
                    &after.receipts.iter().map(|r| (r.action, r.outcome)).collect::<Vec<_>>(),
                    executing_since.elapsed().as_millis() as u64,
                );
                if ceh_browser::take_scroll_fallback() {
                    row["scroll_fallback"] = serde_json::json!(true);
                }
                // Where a field entry stopped (a fixed check name and the field, never a typed value).
                if let Some(reason) = ceh_browser::take_preparation_reason() {
                    row["entry_stopped"] = serde_json::json!(reason);
                }
                // Why the office/service step stopped (`office_not_found` | `service_not_offered`).
                // The flow already holds with this reason; the hold path saves the stop report, so only
                // the diagnostics row records the name here.
                if let Some(reason) = ceh_browser::take_prepare_reason() {
                    row["selection_stopped"] = serde_json::json!(reason);
                }
                diagnostics.step(row);
                crate::session_report::with(|recorder| recorder.progressed());
                if stale_attention && !manual && acts_on_page(&effects) {
                    stale_attention = false;
                    update(state, |s| s.attention = false)?;
                }
                if profile.fill_mode == "copy" && after.applicant_prepared {
                    let identity = driver.copied_budget_identity(browser.connection(), &after.observation)
                        .map_err(|_| "appointment_budget_unavailable")?;
                    if copied_budget_identity.as_ref() != Some(&identity) {
                        let next = ceh_store::appointment_budget::BudgetStore::open_for_document(
                            &root.join("data"), profile, Some((&identity.0, &identity.1)),
                        ).map_err(|_| "appointment_budget_unavailable")?;
                        let before = std::mem::replace(
                            &mut budget,
                            next.load().map_err(|_| "appointment_budget_unavailable")?,
                        );
                        let now = crate::current_time()?;
                        budget.carry_today_choices_from(&before, now, appointment_policy);
                        next.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                        let previous = std::mem::replace(&mut budget_store, next);
                        if initial_budget_store.is_none() {
                            initial_budget_store = Some(previous);
                        }
                        copied_budget_identity = Some(identity);
                    }
                }
                if let Some((prior_budget, prior_observer)) = prior_budget {
                    // The request was counted before it was sent; an undelivered click gives the attempt back.
                    if !after.receipts.iter().any(|receipt| receipt.action == request_action && receipt.outcome != DispatchOutcome::NotDispatched) {
                        budget = prior_budget;
                        observer = prior_observer;
                        budget_store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
                    }
                }
                if entering_auth {
                    match after.receipts.iter().find(|receipt| receipt.action == ActionKind::Auth).map(|receipt| receipt.outcome) {
                        Some(DispatchOutcome::Dispatched) => {}
                        Some(DispatchOutcome::Unknown) => recover_failure!("browser_auth_entry_unconfirmed", Some(acted_document)),
                        _ => recover_failure!("browser_auth_entry_unavailable", Some(acted_document)),
                    }
                }
                if manual {
                    let details =
                        serde_json::to_value(&after.details).map_err(|_| "search_unavailable")?;
                    stats
                        .enrich_booking(&mut db, &after.observation.document, &details)
                        .map_err(|_| "statistics_unavailable")?;
                    journal.booking(&after.observation.document, &details);
                    notifications.observe(ceh_services::notifications::NotificationStateInput {
                        document: Some(after.observation.document.as_str().to_owned()),
                        page: after.observation.kind,
                        attention: true,
                        booking_handoff: true,
                        booking_details: Some(details.clone()),
                        booking_calendar: after.calendar,
                        booking_details_pending: false,
                        ..Default::default()
                    });
                    stats
                        .set_phase(&mut db, "booking_handoff", wall()?, mono())
                        .map_err(|_| "statistics_unavailable")?;
                }
                for receipt in &after.receipts {
                    if receipt.outcome != DispatchOutcome::Dispatched {
                        continue;
                    }
                    operation = operation.checked_add(1).ok_or("search_unavailable")?;
                    let id = OperationId::new(format!("action-{operation}"))
                        .map_err(|_| "search_unavailable")?;
                    stats
                        .operation(
                            &mut db,
                            CounterKind::AutomationAction,
                            id.clone(),
                            ControlMode::Automatic,
                            wall()?,
                        )
                        .map_err(|_| "statistics_unavailable")?;
                    let check = crate::counts_as_check(receipt.action) || (repeats_appointment && receipt.action == request_action);
                    if check {
                        stats
                            .operation(
                                &mut db,
                                CounterKind::Check,
                                id,
                                ControlMode::Automatic,
                                wall()?,
                            )
                            .map_err(|_| "statistics_unavailable")?;
                    }
                    journal
                        .event(
                            if check {
                                JournalEvent::Check
                            } else {
                                JournalEvent::ActionCompleted
                            },
                            Some(receipt.document.clone()),
                            Some(after.observation.kind),
                            false,
                            wall()?,
                        )
                        .map_err(|_| "search_unavailable")?;
                }
                // Navigation recoveries ran inside `driver.execute`; a restart belongs to this lifecycle owner.
                if let Some(request) = effects.iter().find_map(|effect| match effect {
                    FlowEffect::Recover { action, .. } => crate::restart::RestartRequest::from_action(action, observed_kind),
                    _ => None,
                }) {
                    *carry = driver.recovery_carry();
                    journal
                        .event(JournalEvent::FlowRestart, None, None, false, wall()?)
                        .map_err(|_| "search_unavailable")?;
                    match request.kind() {
                        crate::restart::RestartKind::NewSession => return Ok(SessionEnd::NewSession(request)),
                        crate::restart::RestartKind::NewPass => {
                            // Same window and profile, a fresh flow from the entry page (Python new `AssistRunner`).
                            new_pass!();
                            continue;
                        }
                    }
                }
                let phase = if manual {
                    "booking_handoff"
                } else if attention {
                    "manual"
                } else if wait {
                    "waiting"
                } else {
                    "working"
                };
                stats
                    .set_phase(&mut db, phase, wall()?, mono())
                    .map_err(|_| "statistics_unavailable")?;
                journal
                    .phase(
                        if attention {
                            JournalMode::Manual
                        } else if wait {
                            JournalMode::Waiting
                        } else {
                            JournalMode::Working
                        },
                        deadline.map(|v| (v - at).max(0) as f64 / 1000.0),
                        wall()?,
                    )
                    .map_err(|_| "search_unavailable")?;
            } else {
                stats
                    .heartbeat(&mut db, wall()?, mono())
                    .map_err(|_| "statistics_unavailable")?;
            }
            // Stored before it is published: the Work tab reads the saved log when the rows change.
            if let Some(log) = log.as_mut() {
                log.record(journal.rows());
            }
            update(state, |s| {
                s.paused = paused;
                s.rows = journal.rows().to_vec();
                s.counters = stats.counters();
            })?;
            sequence = sequence.checked_add(1).ok_or("search_unavailable")?;
            diagnostics.window_state(browser.connection(), &context);
            // Learning mode (developer): the page as it is now, in any control mode, at most every 1.5 s.
            if let Some(recorder) = learning.as_mut()
                && recorder.due(Instant::now())
            {
                // While a person drives (pause or manual) nobody reads the events: drop a flood instead of failing.
                let person_drives = driver.control().mode() != ControlMode::Automatic;
                browser.connection().set_drop_events_on_overflow(person_drives);
                match ceh_browser::learning::read_page(browser.connection(), &serde_json::json!({"context": &context, "sandbox": "ceh"})) {
                    Ok(page) => {
                        // A screenshot needs a confirmed unlocked screen before and after it, as for the diagnostics.
                        let unlocked = || crate::search_diagnostics::console_capture_state() == crate::diagnostic_capture::CaptureState::Unlocked;
                        let load = page.load.clone();
                        // The copy is kept only if it was read from the recorded document: the page's load stamp,
                        // read again in the copy's realm, must be the recorded one (a navigation in between drops it).
                        if let Some(index) = recorder.record(page)
                            && let Some(copy) = ceh_browser::evidence::read_page(browser.connection(), &context, unlocked())
                            && ceh_browser::learning::read_page(browser.connection(), &serde_json::json!({"realm": &copy.realm}))
                                .is_ok_and(|same| same.load == load)
                        {
                            recorder.attach(index, &copy.html, copy.image.as_deref().filter(|_| unlocked()));
                        }
                    }
                    Err(ceh_browser::learning::ReadFailure::Call(error)) => recorder.note(&format!("read_failed_call:{error:?}")),
                    Err(ceh_browser::learning::ReadFailure::Empty) => recorder.note("read_empty"),
                    Err(ceh_browser::learning::ReadFailure::Invalid) => recorder.note("read_invalid"),
                }
                if person_drives {
                    diagnostics.flush_handoff_network(browser.connection(), &mut driver);
                    browser.connection().take_events();
                }
            }
            // On a pause the person drives and no step reads the page; a booking handoff is left alone.
            if paused && !manual {
                diagnostics.paused_page(browser.connection(), &context);
            }
            if manual || paused {
                diagnostics.flush_handoff_network(browser.connection(), &mut driver);
            }
            diagnostics.flush_timeline(browser.connection(), &mut driver);
            let change = presenter
                .update(
                    &driver.control(),
                    sequence,
                    mono(),
                    crate::session_presentation::PresentationFrame {
                        active: true,
                        browser_retained: manual,
                        sound_enabled,
                        repeat_alert: !matches!(
                            state.lock().map_err(|_| "search_unavailable")?.page,
                            Some(PageKind::AuthWait | PageKind::Loading)
                        ),
                        ..Default::default()
                    },
                    &effects,
                )
                .map_err(|_| "search_control_failed")?;
            if let Ok(mut player) = sound.lock() {
                let _ =
                    crate::session_presentation::apply_native(window, root, &mut player, change, Some(&mut presenter));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    })();
    diagnostics.flush_timeline(browser.connection(), &mut driver);
    diagnostics.stop_collector(browser.connection(), &mut driver);
    diagnostics.finish(&mut driver);
    // Distinguish a missing browser or tab from a confirmed Stop before recording the end.
    let result = crate::closed_window_stop_settled(result, SessionEnd::BrowserLost, crate::CLOSING_WINDOW_LOOKS, || browser.page_open(), || crate::closing_window_pause(cancelled));
    let stopped = cancelled.load(Ordering::Acquire);
    let result = if stopped && matches!(result, Ok(SessionEnd::BrowserLost)) {
        Ok(SessionEnd::Finished)
    } else {
        crate::requested_stop_is_a_stop(result, SessionEnd::Finished, stopped)
    };
    let at = wall()?;
    let reason = if result.is_err() || matches!(result, Ok(SessionEnd::BrowserLost)) { "error" } else { "stopped" };
    stats
        .finish(&mut db, at, mono(), reason)
        .map_err(|_| "statistics_unavailable")?;
    // The outer worker records a browser loss even if it happens before this session loop starts.
    if !matches!(result, Ok(SessionEnd::NewSession(_) | SessionEnd::BrowserLost)) {
        // An error ends the open step as failed; only a stop is the person's.
        if result.is_err() {
            let event = if result.as_ref().err() == Some(&"search_event_gap") {
                JournalEvent::BrowserEventGap
            } else {
                JournalEvent::FatalError
            };
            journal
                .event(event, None, None, false, at)
                .map_err(|_| "search_unavailable")?;
        }
        journal
            .event(JournalEvent::Finish, None, None, result.is_ok(), at)
            .map_err(|_| "search_unavailable")?;
    }
    if let Some(log) = log.as_mut() {
        log.record(journal.rows());
    }
    update(state, |s| {
        s.rows = journal.rows().to_vec();
        s.counters = stats.counters();
    })?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_supported_browser_id_has_an_engine_and_an_unknown_one_has_none() {
        use ceh_browser::firefox::ProfileKind;
        assert!(Engine::of("firefox") == Some(Engine::Firefox));
        assert!(Engine::of("chromium") == Some(Engine::Chromium(ProfileKind::Chromium)));
        assert!(Engine::of("chrome") == Some(Engine::Chromium(ProfileKind::Chrome)));
        assert!(Engine::of("netscape").is_none());
    }
    #[test]
    fn a_browser_is_named_in_the_report_by_the_id_the_profile_uses() {
        for id in ["firefox", "chrome", "brave", "chromium"] {
            assert_eq!(Engine::of(id).unwrap().family(), id);
        }
    }
    #[test]
    fn a_browser_the_person_closed_leaves_no_attention_manual_mode_or_process_behind() {
        let mut state = SearchSnapshot { attention: true, manual: true, browser_pid: Some(4242), active: true, page: Some(PageKind::Auth), ..Default::default() };
        clear_closed_browser(&mut state);
        assert!(!state.attention && !state.manual && state.browser_pid.is_none());
        assert!(state.page.is_none(), "the page of a window that is gone is not shown any more");
        assert!(state.active, "ending the search itself is another step");
    }
    #[test]
    fn a_step_that_only_accepts_the_cookie_banner_skips_the_reading_pause() {
        use ceh_core::model::{DocumentGuard, DocumentId, SessionId};
        let guard = DocumentGuard { session: SessionId::new("s").unwrap(), epoch: 1, document: DocumentId::new("d").unwrap(), expected_page: PageKind::Province };
        assert!(only_cookie_banner(&[FlowEffect::AcceptCookies { guard: guard.clone() }]));
        assert!(!only_cookie_banner(&[]), "no effect is not a banner");
        assert!(!only_cookie_banner(&[FlowEffect::Alert]));
        assert!(!only_cookie_banner(&[FlowEffect::AcceptCookies { guard: guard.clone() }, FlowEffect::Prepare { guard, action: ceh_core::model::ActionKind::Province }]), "a page step is read first");
    }
    #[test]
    fn held_attention_does_not_restart_active_time_on_empty_polls() {
        assert!(attention_state(false, false, false, &[FlowEffect::Alert]));
        assert!(attention_state(true, false, false, &[]));
        assert!(!attention_state(true, true, false, &[]));
        assert!(!attention_state(true, false, false, &[FlowEffect::Silence]));
        assert!(attention_state(false, true, true, &[]));
    }
    #[test]
    fn only_a_step_on_the_page_clears_the_stale_mark() {
        let guard = DocumentGuard { session: SessionId::new("s").unwrap(), epoch: 1, document: DocumentId::new("d").unwrap(), expected_page: PageKind::ApplicantNoSlots };
        assert!(acts_on_page(&[FlowEffect::Reload { guard: guard.clone() }]));
        assert!(!acts_on_page(&[FlowEffect::ReobserveAt(1)]), "a poll does not prove the search moved on");
        assert!(!acts_on_page(&[]));
        assert!(!acts_on_page(&[FlowEffect::Reload { guard }, FlowEffect::Alert]), "the flow's own alert stays");
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    #[test]
    fn superseded_resume_does_not_abort_newer_pause() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/profile-validation.json"
        ))
        .unwrap();
        let profile =
            serde_json::from_value(fixture["cases"][0]["expected"]["normalized"].clone()).unwrap();
        let session = SessionId::new("control-race").unwrap();
        let gate = DispatchGate::new(session.clone());
        let mut driver = SessionDriver::new(
            "context",
            session,
            profile,
            Default::default(),
            gate.clone(),
        )
        .unwrap();
        let first = gate.interrupt().unwrap();
        let second = gate.interrupt().unwrap();
        let third = gate.interrupt().unwrap();
        apply_worker_control(
            &mut driver,
            &gate,
            &Message {
                command: Control::Pause,
                generation: first,
            },
            10,
        )
        .unwrap();
        apply_worker_control(
            &mut driver,
            &gate,
            &Message {
                command: Control::Resume,
                generation: second,
            },
            20,
        )
        .unwrap();
        apply_worker_control(
            &mut driver,
            &gate,
            &Message {
                command: Control::Pause,
                generation: third,
            },
            30,
        )
        .unwrap();
        assert_eq!(driver.control().mode(), ControlMode::Paused);
        let fourth = gate.interrupt().unwrap();
        apply_worker_control(
            &mut driver,
            &gate,
            &Message {
                command: Control::Resume,
                generation: fourth,
            },
            40,
        )
        .unwrap();
        assert_eq!(driver.control().mode(), ControlMode::Automatic);
    }
    #[test]
    fn observation_retries_slow_down_and_terminal_failure_is_visible() {
        assert_eq!(observation_retry_ms(1), 500);
        assert_eq!(observation_retry_ms(5), 30_000);
        assert_eq!(observation_retry_ms(u32::MAX), 30_000);
        use crate::session_presentation::SoundCommand;
        let failure = terminal_change(false, true, true);
        assert_eq!(failure.icon, Some(crate::presentation::IconStatus::Error));
        assert_eq!(failure.sound, SoundCommand::Play);
        assert_eq!(terminal_change(true, true, true).sound, SoundCommand::Stop);
        assert_eq!(
            terminal_change(false, true, false).sound,
            SoundCommand::Stop
        );
    }
}

#[cfg(test)]
mod certificate_restart_tests {
    use super::*;
    #[test]
    fn a_site_certificate_failure_gets_a_new_browser_three_times_in_a_row_then_the_search_stops() {
        use ceh_core::{model::PageKind, recovery::RecoveryAction};
        let certificate = crate::restart::RestartRequest::from_action(&RecoveryAction::Restart { clear_profile: false, reopen: true }, PageKind::Unreachable).unwrap();
        assert_eq!(certificate.reason, crate::restart::CERTIFICATE_RESTART);
        assert!(!certificate.clear_profile, "the profile and its cookies are kept");
        assert_eq!(certificate.kind(), crate::restart::RestartKind::NewSession);
        let other = crate::restart::RestartRequest::from_action(&RecoveryAction::Restart { clear_profile: true, reopen: false }, PageKind::Blocked).unwrap();
        let start = Instant::now();
        let mut restarts = super::CertificateRestarts::default();
        for n in 0..3 {
            assert!(restarts.allow(&certificate, start + Duration::from_secs(10 * n)), "restart {n}");
        }
        // Other restarts are never counted or refused.
        assert!(restarts.allow(&other, start + Duration::from_secs(35)));
        assert!(!restarts.allow(&certificate, start + Duration::from_secs(40)), "the fourth in a row stops the search");
        // A page of the site opened by one of the new browsers ends the run of failures.
        assert!(super::site_opened(PageKind::Province) && super::site_opened(PageKind::Applicant));
        for error in [PageKind::Unreachable, PageKind::Loading, PageKind::Blocked, PageKind::ServerError] {
            assert!(!super::site_opened(error), "{error:?}");
        }
        // A failure long after the last one starts a new count.
        let mut later = super::CertificateRestarts::default();
        assert!(later.allow(&certificate, start));
        assert!(later.allow(&certificate, start + Duration::from_secs(5)));
        assert!(later.allow(&certificate, start + Duration::from_secs(5 + 11 * 60)));
        assert!(later.allow(&certificate, start + Duration::from_secs(10 + 11 * 60)));
        assert!(later.allow(&certificate, start + Duration::from_secs(15 + 11 * 60)));
    }
}

#[cfg(test)]
mod budget_snapshot_tests {
    use super::*;
    use ceh_core::{appointment_budget::{AppointmentBudget, AppointmentPolicy}, wire::parse_rfc3339};

    #[test]
    fn snapshot_carries_the_budget_summary_and_clears_it_when_the_search_ends() {
        let state = Mutex::new(SearchSnapshot::default());
        assert!(serde_json::to_value(state.lock().unwrap().clone()).unwrap()["appointment_budget"].is_null());
        let now = parse_rfc3339("2026-11-10T11:00:00Z").unwrap();
        let mut budget = AppointmentBudget::default();
        let policy = AppointmentPolicy::default();
        budget.submitted(now, &policy);
        publish_budget(&state, &mut budget, now, &policy, false).unwrap();
        let json = serde_json::to_value(state.lock().unwrap().clone()).unwrap();
        let summary = &json["appointment_budget"];
        assert_eq!((summary["target"].as_u64(), summary["sent"].as_u64(), summary["wait_reason"].as_str()), (Some(10), Some(1), Some("minimum_pause")));
        assert!(summary["ready"].is_string());
        clear_budget(&state).unwrap();
        assert!(serde_json::to_value(state.lock().unwrap().clone()).unwrap()["appointment_budget"].is_null());
    }

    #[test]
    fn publishing_the_budget_does_not_touch_other_snapshot_fields() {
        let state = Mutex::new(SearchSnapshot { profile: Some("p".into()), active: true, ..Default::default() });
        let now = parse_rfc3339("2026-11-10T11:00:00Z").unwrap();
        publish_budget(&state, &mut AppointmentBudget::default(), now, &AppointmentPolicy::default(), true).unwrap();
        let snapshot = state.lock().unwrap().clone();
        assert!(snapshot.active && snapshot.profile.as_deref() == Some("p") && snapshot.appointment_budget.is_some());
    }
}

#[cfg(test)]
mod report_saving_tests {
    use super::*;
    use crate::session_report::{PendingReport, RETRY_DELAY};

    /// What the top of the worker loop does on every pass, whatever mode the search is in (running, paused, or
    /// unable to observe the page): it calls `save_pending_report`. Here the storage is away for a while and then back.
    #[test]
    fn a_pending_report_is_saved_and_published_when_the_storage_comes_back() {
        crate::session_report::begin();
        crate::session_report::with(|recorder| {
            let observation = ceh_core::model::Observation {
                document: ceh_core::model::DocumentId::new("doc").unwrap(),
                kind: PageKind::Office,
                method: ceh_core::model::RequestMethod::Get,
                operation_code: false,
                variant: String::new(),
            };
            recorder.page("t", &observation, &[FlowEffect::Hold], &serde_json::json!({"flow": {"phase": "held"}}));
        });
        let state = Mutex::new(SearchSnapshot::default());
        let folder = tempfile::tempdir().unwrap();
        // The data folder cannot be created while a plain file sits where it should be.
        let root = folder.path().join("data-root");
        std::fs::write(&root, "not a folder").unwrap();
        let mut pending = PendingReport::default();
        pending.request_stop("no_handler_for_page", "the search stopped");
        let start = Instant::now();

        save_pending_report_at(&root, &state, &mut pending, start);
        assert_eq!(state.lock().unwrap().report_id, None, "the save failed, nothing is published");
        save_pending_report_at(&root, &state, &mut pending, start + RETRY_DELAY);
        assert_eq!(state.lock().unwrap().report_id, None, "still failing, still pending");

        // The storage is back: the next due pass saves the same report and publishes its id.
        std::fs::remove_file(&root).unwrap();
        save_pending_report_at(&root, &state, &mut pending, start + RETRY_DELAY * 3);
        let id = state.lock().unwrap().report_id.clone().expect("the report is published after the save");
        assert!(crate::startup_report::clipboard_text(&root, "", &id).unwrap().contains("no_handler_for_page"));
        // Done: a later pass does nothing.
        save_pending_report_at(&root, &state, &mut pending, start + RETRY_DELAY * 4);
        assert_eq!(state.lock().unwrap().report_id.as_deref(), Some(id.as_str()));
        crate::session_report::begin();
    }
}

/// True when the step does nothing but accept the cookie banner.
pub(crate) fn only_cookie_banner(effects: &[FlowEffect]) -> bool {
    !effects.is_empty() && effects.iter().all(|effect| matches!(effect, FlowEffect::AcceptCookies { .. }))
}
