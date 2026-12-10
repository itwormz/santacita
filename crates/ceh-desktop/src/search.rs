//! Native owned search worker. UI supplies profile IDs and controls, never page facts.
mod worker;

pub use worker::Engine;
use worker::{clear_budget, run, save_stop_report, terminal_change, update};
use ceh_browser::{DispatchGate, firefox::FirefoxInstallation};
use ceh_core::{
    budget_commands::BudgetCommand,
    journal::JournalRow,
    model::PageKind,
    statistics::Counters,
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    time::Instant,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc},
};
#[derive(Clone, Default, Serialize)]
pub struct SearchSnapshot {
    pub profile: Option<String>,
    pub active: bool,
    pub paused: bool,
    pub manual: bool,
    pub browser_pid: Option<u32>,
    pub page: Option<PageKind>,
    pub deadline: Option<i64>,
    pub attention: bool,
    pub error: Option<&'static str>,
    /// A non-fatal notice for the window (the search keeps running).
    pub warning: Option<&'static str>,
    /// Id of the startup report saved for a failed start (`CEH-<id>`); the window offers to copy it.
    pub report_id: Option<String>,
    pub rows: Vec<JournalRow>,
    pub counters: Counters,
    /// Today's budget (Python `summary()` keys) while a search runs; the window shows it and its wait reason.
    pub appointment_budget: Option<ceh_core::appointment_budget::BudgetSummary>,
    pub revision: u64,
    pub worker_idle_ms: Option<u64>,
    /// When this search started (Unix ms) and its browser (`firefox`, `chrome`, …): the Telegram menu shows them.
    pub started_at: Option<i64>,
    pub browser: Option<String>,
    /// The office's last lot (Recogida de TIE) as this search last read it; `None` until a page shows one.
    pub lot: Option<String>,
    #[serde(skip)]
    worker_tick: Option<Instant>,
    #[serde(skip)]
    pub start_revision: u64,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Pause,
    Resume,
    Stop,
}
/// Changes applied to a running search at the next tick.
enum LiveCommand {
    Budget(BudgetCommand),
    /// Start a new pass from the entry page in the same session (Try now).
    FreshPass,
    /// "Restart session" (Python `restart`): the browser is closed, its profile cleared, a new one started at once.
    ManualRestart,
    /// The person asked to continue searching after the booking handoff.
    Resume,
    Booking(ceh_services::notifications::BookingRequest),
    /// Boxed: the timings are many times larger than every other command.
    Timings(Box<ceh_core::timings::AssistTimings>),
}
struct Message {
    command: Control,
    generation: u64,
}
struct Handle {
    sender: mpsc::SyncSender<Message>,
    live: mpsc::Sender<LiveCommand>,
    gate: Arc<Mutex<Option<DispatchGate>>>,
    cancelled: Arc<AtomicBool>,
}
/// What closing the window requires (Python `closeEvent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosePlan {
    /// No search runs: the window closes at once.
    CloseNow,
    /// The app's own automation stops and its browser is closed, then the window closes.
    StopAndCloseBrowser,
    /// A browser handed to the person (a booking in progress) is never closed by the app.
    StopKeepBrowser,
}
pub fn close_plan(active: bool, manual: bool) -> ClosePlan {
    match (active, manual) {
        (false, _) => ClosePlan::CloseNow,
        (true, false) => ClosePlan::StopAndCloseBrowser,
        (true, true) => ClosePlan::StopKeepBrowser,
    }
}
#[derive(Default)]
pub struct SearchController {
    state: Arc<Mutex<SearchSnapshot>>,
    handle: Mutex<Option<Handle>>,
    /// Set when the window closes during an automatic search: its browser is closed with the search.
    close_browser: Arc<AtomicBool>,
}
impl SearchController {
    /// Whether the developer window's site check may open a browser now: never while a search runs. `active` is set
    /// before the search thread starts and cleared only when it has ended, so it covers the browser launch, every
    /// replacement browser and the stop; an unreadable state counts as running.
    pub fn site_check_allowed(&self) -> bool {
        self.snapshot().is_ok_and(|s| !s.active)
    }
    pub fn snapshot(&self) -> Result<SearchSnapshot, &'static str> {
        self.state
            .lock()
            .map(|s| {
                let mut snapshot = s.clone();
                snapshot.worker_idle_ms = s.worker_tick.filter(|_| s.active)
                    .map(|tick| tick.elapsed().as_millis() as u64);
                snapshot
            })
            .map_err(|_| "search_unavailable")
    }
    /// Prepare to close the window: stops a running search (closing its browser unless it was handed to
    /// the person) and tells the caller whether to wait for the search thread to end.
    pub fn shutdown(&self) -> ClosePlan {
        let Ok(snapshot) = self.snapshot() else { return ClosePlan::CloseNow };
        let plan = close_plan(snapshot.active, snapshot.manual);
        if plan == ClosePlan::StopAndCloseBrowser {
            self.close_browser.store(true, Ordering::Release);
        }
        if plan != ClosePlan::CloseNow {
            let _ = self.control(Control::Stop);
        }
        plan
    }
    pub fn control(&self, command: Control) -> Result<(), &'static str> {
        self.control_for_profile(command, None)
    }
    pub fn control_for_profile(&self, command: Control, profile: Option<&str>) -> Result<(), &'static str> {
        let handle = self.handle.lock().map_err(|_| "search_unavailable")?;
        let h = handle.as_ref().ok_or("search_not_running")?;
        self.check_control_target(profile)?;
        let generation = h
            .gate
            .lock()
            .map_err(|_| "search_unavailable")?
            .as_ref()
            .map(|g| g.interrupt())
            .transpose()
            .map_err(|_| "search_unavailable")?
            .unwrap_or(0);
        if matches!(command, Control::Stop) {
            h.cancelled.store(true, Ordering::Release);
        }
        h.sender
            .try_send(Message {
                command,
                generation,
            })
            .map_err(|_| "search_busy")
    }
    /// Budget commands act on the running search only; an idle controller refuses them.
    pub fn budget_command(&self, command: BudgetCommand) -> Result<(), &'static str> {
        // Refuse here, where the caller can be told, instead of silently dropping it in the worker.
        match &command {
            BudgetCommand::SetDailyTarget(Some(target)) if *target == 0 || *target > i32::MAX as u32 => {
                return Err("invalid_target");
            }
            BudgetCommand::TryNow if self.snapshot()?.manual => return Err("search_manual"),
            _ => {}
        }
        let try_now = command == BudgetCommand::TryNow;
        self.send_live(LiveCommand::Budget(command))?;
        if try_now {
            self.send_live(LiveCommand::FreshPass)?;
        }
        Ok(())
    }
    /// Continue searching after the date-selection handoff: only while the person owns the browser.
    pub fn resume_search(&self) -> Result<(), &'static str> {
        if !self.snapshot()?.manual {
            return Err("search_not_manual");
        }
        self.send_live(LiveCommand::Resume)
    }
    /// Re-read the active profile's saved timings and appointment policy and apply them to the run.
    pub fn refresh_settings(&self, root: &Path) -> Result<(), &'static str> {
        let id = self.snapshot()?.profile.ok_or("search_not_running")?;
        if !self.snapshot()?.active {
            return Err("search_not_running");
        }
        let bundle = ceh_store::profiles::read_profiles(&root.join("tasks.yml"), crate::catalog(), crate::system_language())
            .map_err(|_| "profiles_unavailable")?;
        let loaded = bundle
            .profiles
            .into_iter()
            .find(|p| p.validation.normalized.id == id)
            .ok_or("profile_missing")?;
        if !loaded.validation.errors.is_empty() {
            return Err("profile_invalid");
        }
        let timings = loaded.timings.ok_or("profile_invalid")?;
        let policy = loaded.appointment_policy.ok_or("profile_invalid")?;
        self.send_live(LiveCommand::Timings(Box::new(timings)))?;
        self.send_live(LiveCommand::Budget(BudgetCommand::ApplyPolicy(policy)))
    }
    /// A new browser session with a cleared profile (Python `restart`: `ручной перезапуск`, immediate).
    pub fn restart(&self) -> Result<(), &'static str> {
        self.send_live(LiveCommand::ManualRestart)
    }
    pub fn restart_for_profile(&self, profile: &str) -> Result<(), &'static str> {
        self.send_live_for_profile(Some(profile), [LiveCommand::ManualRestart])
    }
    pub fn start_over_for_profile(&self, profile: &str) -> Result<(), &'static str> {
        self.send_live_for_profile(Some(profile), [LiveCommand::FreshPass])
    }
    pub fn try_now_for_profile(&self, profile: &str) -> Result<(), &'static str> {
        self.send_live_for_profile(Some(profile), [
            LiveCommand::Budget(BudgetCommand::TryNow), LiveCommand::FreshPass,
        ])
    }
    fn send_live(&self, command: LiveCommand) -> Result<(), &'static str> {
        self.send_live_for_profile(None, std::iter::once(command))
    }
    fn send_live_for_profile(&self, profile: Option<&str>, commands: impl IntoIterator<Item = LiveCommand>) -> Result<(), &'static str> {
        let handle = self.handle.lock().map_err(|_| "search_unavailable")?;
        let h = handle.as_ref().ok_or("search_not_running")?;
        self.check_control_target(profile)?;
        for command in commands {
            h.live.send(command).map_err(|_| "search_not_running")?;
        }
        Ok(())
    }
    fn check_control_target(&self, profile: Option<&str>) -> Result<(), &'static str> {
        let state = self.snapshot()?;
        if !state.active || profile.is_some_and(|id| state.profile.as_deref() != Some(id)) {
            return Err("search_not_running");
        }
        if profile.is_some() && state.manual {
            return Err("search_manual");
        }
        Ok(())
    }
    pub fn start(
        &self,
        root: &Path,
        id: &str,
        window: tauri::WebviewWindow,
        sound: Arc<Mutex<crate::sound::SoundPlayback>>,
    ) -> Result<(), &'static str> {
        let mut handle = self.handle.lock().map_err(|_| "search_unavailable")?;
        if self.snapshot()?.active {
            return Err("search_already_running");
        }
        let bundle =
            ceh_store::profiles::read_profiles(&root.join("tasks.yml"), crate::catalog(), crate::system_language())
                .map_err(|_| "profiles_unavailable")?;
        let language = bundle.preferences.language.clone();
        let loaded = bundle
            .profiles
            .into_iter()
            .find(|p| p.validation.normalized.id == id)
            .ok_or("profile_missing")?;
        if !loaded.validation.errors.is_empty() {
            return Err("profile_invalid");
        }
        match Engine::of(&loaded.validation.normalized.browser) {
            Some(Engine::Firefox) => {
                FirefoxInstallation::discover().map_err(|_| "firefox_not_installed")?;
            }
            Some(Engine::Chromium(kind)) => {
                ceh_browser::chromium::ChromiumInstallation::discover(kind).map_err(|_| "browser_not_installed")?;
            }
            None => return Err("browser_unsupported"),
        }
        let profile = loaded.validation.normalized;
        let timings = loaded.timings.ok_or("profile_invalid")?;
        let appointment_policy = loaded.appointment_policy.ok_or("profile_invalid")?;
        // Secrets of enabled channels are read now, before any browser opens; unreadable ones stop the start.
        let vault = ceh_services::secrets::Vault::new(ceh_services::secrets::native::NativeBackend::new());
        let (notification_config, prepared) = crate::notification_worker::prepare_for_start(root, id, &vault)?;
        let http = ceh_services::notifications::HttpDelivery::new()
            .and_then(|http| http.with_outbox(root, id, &notification_config))
            .map_err(|_| "notification_transport_unavailable")?;
        let outbox = http.clone();
        let (live, live_receiver) = mpsc::channel();
        let booking: ceh_services::notifications::BookingHandler = {
            let live = live.clone();
            Arc::new(move |request| live.send(LiveCommand::Booking(request)).is_ok())
        };
        let mut notifications = crate::notification_worker::LiveNotifications::start_with_outbox(
            crate::notification_worker::LiveSettings {
                profile_id: id.to_owned(),
                label: profile.label.clone(),
                province: profile.province.clone(),
                language,
                config: notification_config,
                browser: crate::notification_worker::browser_label(&profile.browser).into(),
                run_id: uuid::Uuid::new_v4().to_string(),
                service: crate::notification_worker::service_label(&profile.procedure),
                access: crate::notification_worker::access_label(&profile.access_mode, &profile.clave_method),
                timezone: profile.timezone.clone(),
            },
            prepared,
            move |intent, prepared| ceh_services::notifications::deliver_intent_with_booking_handler(intent, prepared, &http, Some(booking.clone())),
            |_, _| {},
            Some(outbox),
        );
        let (sender, receiver) = mpsc::sync_channel(32);
        let gate = Arc::new(Mutex::new(None));
        let cancelled = Arc::new(AtomicBool::new(false));
        let revision = self.snapshot()?.revision.wrapping_add(1);
        // The previous search's steps are forgotten together with its snapshot: a report copied before the new worker
        // reaches its first page shows the new search's state, never with the old one's settings and steps.
        crate::session_report::begin_search(revision);
        crate::startup_report::forget_launch();
        *self.state.lock().map_err(|_| "search_unavailable")? = SearchSnapshot {
            profile: Some(id.into()),
            active: true,
            worker_tick: Some(Instant::now()),
            started_at: crate::current_time().ok().map(|now| now.as_millis()),
            browser: Some(profile.browser.clone()),
            start_revision: revision,
            revision,
            ..Default::default()
        };
        let state = self.state.clone();
        let root = root.to_owned();
        let browser_name = profile.browser.clone();
        let worker_gate = gate.clone();
        let stop = cancelled.clone();
        self.close_browser.store(false, Ordering::Release);
        let close_browser = self.close_browser.clone();
        std::thread::Builder::new()
            .name("ceh-firefox".into())
            .spawn(move || {
                let result = run(
                    &root,
                    profile,
                    timings,
                    appointment_policy,
                    &receiver,
                    &live_receiver,
                    &mut notifications,
                    &worker_gate,
                    &stop,
                    &state,
                    &window,
                    &sound,
                    &close_browser,
                );
                crate::session_report::live_finished();
                let requested_stop = stop.load(Ordering::Acquire);
                let busy = result == Err("browser_profile_busy");
                let start_failure = crate::startup_report::take_start_failure();
                let held_by = ceh_browser::firefox::take_busy_holder();
                // How the search ended, for the report a person copies later (codes and a browser family only).
                crate::app_events::record(&root, "search_ended", serde_json::json!({
                    "result": result.as_ref().map_or_else(|code| *code, |_| "finished"),
                    "stopped_by_person": requested_stop,
                    "browser": Engine::of(&browser_name).map(Engine::family),
                    "start_failure": start_failure.map(|(_, reason)| reason),
                    "held_by": held_by,
                }));
                if let Err(code) = &result
                    && !requested_stop
                {
                    let home = crate::home_dir();
                    // The worker noted which browser failed to start and why; without a note the profile's browser stands.
                    let facts = match start_failure {
                        Some((family, reason)) => crate::startup_report::StartFacts { family, found: reason != "not_installed", reason: Some(reason), detail: ceh_browser::firefox::take_start_detail().map(|d| crate::startup_report::StartDetail { browser_version: d.browser_version, elapsed_ms: d.elapsed_ms, exit_code: d.exit_code, stderr_tail: d.stderr_tail }) },
                        None => {
                            let engine = Engine::of(&browser_name);
                            let found = if engine.is_none_or(|e| e == Engine::Firefox) { FirefoxInstallation::discover().is_ok() } else { true };
                            crate::startup_report::StartFacts { family: engine.map_or("firefox", Engine::family), found, reason: None, detail: None }
                        }
                    };
                    crate::startup_report::note_launch(&facts);
                    let id = crate::current_time().ok().and_then(|now| {
                        // A search that got as far as a page leaves what it saw; one that never started leaves the start report.
                        save_stop_report(&root, &home, code, "the search stopped with an error", now)
                            .or_else(|| crate::startup_report::save_failure_with(&root, &home, code, &facts, now))
                    });
                    let _ = update(&state, |s| s.report_id = id);
                }
                if let Err(code) = &result
                    && !requested_stop
                    && !busy
                {
                    // Where the search stopped and how far it got, besides the reason (fixed names and a number).
                    let (page, checks) = state.lock().map(|s| (s.page, s.counters.checks)).unwrap_or((None, 0));
                    notifications.observe(ceh_services::notifications::NotificationStateInput {
                        failed: true,
                        reason: Some((*code).to_owned()),
                        stop_page: page,
                        checks: Some(checks),
                        ..Default::default()
                    });
                }
                let enabled = ceh_store::profiles::read_profiles(
                    &root.join("tasks.yml"),
                    crate::catalog(),
                    crate::system_language(),
                )
                .is_ok_and(|b| b.preferences.sound);
                if let Ok(mut player) = sound.lock() {
                    let _ = crate::session_presentation::apply_native(
                        &window,
                        &root,
                        &mut player,
                        terminal_change(requested_stop, result.is_err(), enabled),
                        None,
                    );
                }
                let _ = clear_budget(&state);
                if let Ok(mut s) = state.lock() {
                    s.active = false;
                    s.paused = false;
                    s.deadline = None;
                    if let Err(code) = result
                        && !requested_stop
                    {
                        s.error = Some(code);
                        s.attention = true;
                    }
                    s.revision = s.revision.wrapping_add(1);
                }
            })
            .map_err(|_| {
                withdraw_failed_start(&self.state, "search_unavailable");
                "search_unavailable"
            })?;
        *handle = Some(Handle {
            sender,
            live,
            gate,
            cancelled,
        });
        Ok(())
    }
}
/// The state is set to running before the search thread exists; when the system refuses the thread, nothing runs,
/// and the person must not be left looking at a search that never started.
fn withdraw_failed_start(state: &Mutex<SearchSnapshot>, code: &'static str) {
    if let Ok(mut s) = state.lock() {
        s.active = false;
        s.error = Some(code);
        s.attention = true;
        s.revision = s.revision.wrapping_add(1);
    }
}
impl Drop for SearchController {
    fn drop(&mut self) {
        if let Ok(handle) = self.handle.get_mut()
            && let Some(h) = handle.take()
        {
            h.cancelled.store(true, Ordering::Release);
            if let Ok(gate) = h.gate.lock()
                && let Some(gate) = gate.as_ref()
            {
                let _ = gate.interrupt();
            }
        }
    }
}

#[cfg(test)]
mod close_plan_tests {
    use super::*;
    #[test]
    fn closing_the_window_never_kills_a_browser_handed_to_the_person() {
        // Python `closeEvent`: an idle window closes at once; a searching one stops first.
        assert_eq!(close_plan(false, false), ClosePlan::CloseNow);
        assert_eq!(close_plan(false, true), ClosePlan::CloseNow);
        assert_eq!(close_plan(true, false), ClosePlan::StopAndCloseBrowser);
        // A booking in progress stays open: the app only stops its own automation.
        assert_eq!(close_plan(true, true), ClosePlan::StopKeepBrowser);
    }
    #[test]
    fn worker_silence_is_reported_only_while_the_search_is_active() {
        let controller = SearchController::default();
        {
            let mut state = controller.state.lock().unwrap();
            state.active = true;
            state.worker_tick = Instant::now().checked_sub(std::time::Duration::from_secs(601));
        }
        let snapshot = controller.snapshot().unwrap();
        assert!(snapshot.worker_idle_ms.unwrap() >= 600_000);
        controller.state.lock().unwrap().active = false;
        assert_eq!(controller.snapshot().unwrap().worker_idle_ms, None);
    }
    #[test]
    fn shutting_down_an_idle_controller_needs_no_wait() {
        let controller = SearchController::default();
        assert_eq!(controller.shutdown(), ClosePlan::CloseNow);
    }
}

#[cfg(test)]
mod failed_start_tests {
    use super::*;
    #[test]
    fn a_search_whose_thread_could_not_be_started_is_not_left_running() {
        let state = Mutex::new(SearchSnapshot { profile: Some("p".into()), active: true, revision: 4, ..Default::default() });
        withdraw_failed_start(&state, "search_unavailable");
        let after = state.lock().unwrap();
        assert!(!after.active, "the start never ran, so nothing may be shown as running");
        assert_eq!(after.error, Some("search_unavailable"));
        assert!(after.attention);
        assert_eq!(after.revision, 5);
    }
}

#[cfg(test)]
mod live_command_tests {
    use super::*;

    fn running(manual: bool) -> (SearchController, mpsc::Receiver<LiveCommand>, mpsc::Receiver<Message>) {
        let controller = SearchController::default();
        controller.state.lock().unwrap().active = true;
        controller.state.lock().unwrap().manual = manual;
        let (sender, messages) = mpsc::sync_channel(1);
        let (live, commands) = mpsc::channel();
        *controller.handle.lock().unwrap() = Some(Handle {
            sender,
            live,
            gate: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        (controller, commands, messages)
    }

    #[test]
    fn the_site_check_waits_until_the_search_has_ended() {
        assert!(SearchController::default().site_check_allowed(), "no search");
        let (controller, _commands, _messages) = running(false);
        assert!(!controller.site_check_allowed(), "a running search, also while it starts or replaces its browser");
        controller.state.lock().unwrap().active = false;
        assert!(controller.site_check_allowed(), "the search has ended");
    }
    #[test]
    fn invalid_daily_targets_are_refused_before_they_reach_the_worker() {
        let (controller, commands, _messages) = running(false);
        for bad in [0, i32::MAX as u32 + 1, u32::MAX] {
            assert_eq!(controller.budget_command(BudgetCommand::SetDailyTarget(Some(bad))), Err("invalid_target"));
        }
        assert!(commands.try_recv().is_err());
        assert_eq!(controller.budget_command(BudgetCommand::SetDailyTarget(Some(i32::MAX as u32))), Ok(()));
        assert!(commands.try_recv().is_ok());
    }

    #[test]
    fn restart_session_asks_for_a_new_browser_session_not_a_new_pass() {
        let (controller, commands, _messages) = running(false);
        assert_eq!(controller.restart(), Ok(()));
        assert!(matches!(commands.try_recv(), Ok(LiveCommand::ManualRestart)));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn try_now_also_requests_a_fresh_pass_after_the_budget_command() {
        let (controller, commands, _messages) = running(false);
        assert_eq!(controller.budget_command(BudgetCommand::TryNow), Ok(()));
        assert!(matches!(commands.try_recv(), Ok(LiveCommand::Budget(BudgetCommand::TryNow))));
        assert!(matches!(commands.try_recv(), Ok(LiveCommand::FreshPass)));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn resume_is_refused_unless_the_person_owns_the_browser() {
        let (controller, commands, _messages) = running(false);
        assert_eq!(controller.resume_search(), Err("search_not_manual"));
        assert!(commands.try_recv().is_err());
        let (controller, commands, _messages) = running(true);
        assert_eq!(controller.resume_search(), Ok(()));
        assert!(matches!(commands.try_recv(), Ok(LiveCommand::Resume)));
        let idle = SearchController::default();
        assert_eq!(idle.resume_search(), Err("search_not_manual"));
    }

    #[test]
    fn try_now_is_refused_while_the_person_owns_the_browser() {
        let (controller, commands, _messages) = running(true);
        assert_eq!(controller.budget_command(BudgetCommand::TryNow), Err("search_manual"));
        assert!(commands.try_recv().is_err());
        let (controller, commands, _messages) = running(false);
        assert_eq!(controller.budget_command(BudgetCommand::TryNow), Ok(()));
        assert!(commands.try_recv().is_ok());
    }
}
