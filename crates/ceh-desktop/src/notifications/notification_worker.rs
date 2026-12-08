//! Notification delivery for a live search: prepared secrets, an off-thread worker and the planner.
//! Delivery never runs on the browser thread; sending never reads the native vault.
use ceh_services::notifications::{
    DeliveryIntent, DeliveryOutcome, HttpDelivery, NotificationError, NotificationPlanner, NotificationStateInput,
    PreparedNotifications, notification_state, prepare_notifications,
};
use ceh_services::secrets::{Backend, Vault};
use serde_json::Value;
use std::{path::Path, sync::{Arc, mpsc}, thread::JoinHandle};

/// The name of the profile's browser as the messages show it (`Camoufox` in their texts stands for it).
pub fn browser_label(id: &str) -> &'static str {
    match id.to_ascii_lowercase().as_str() {
        "chrome" => "Chrome",
        "brave" => "Brave",
        "edge" => "Edge",
        "chromium" => "Chromium",
        _ => "Firefox",
    }
}
/// Read the secrets of enabled channels before the browser opens. Unreadable secrets stop the start.
pub fn prepare_for_start<B: Backend>(
    root: &Path,
    profile_id: &str,
    vault: &Vault<B>,
) -> Result<(Value, PreparedNotifications), &'static str> {
    let config = crate::notification_editor::runtime_config(root, profile_id).map_err(|_| "profile_invalid")?;
    let prepared = prepare_notifications(profile_id, &config, vault, None)
        .map_err(|_| "notification_secrets_unavailable")?;
    Ok((config, prepared))
}

const MAX_PENDING_NOTIFICATIONS: usize = 32;
type DeliverySink = dyn Fn(&'static str, Result<DeliveryOutcome, NotificationError>) + Send + Sync;

pub struct NotificationWorker {
    sender: Option<mpsc::SyncSender<DeliveryIntent>>,
    sink: Arc<DeliverySink>,
    outbox: Option<HttpDelivery>,
    thread: Option<JoinHandle<()>>,
}
impl NotificationWorker {
    /// Delivery runs off-thread. The sink also receives immediate rejections on the submitting thread and must not block.
    pub fn spawn<D, S>(prepared: PreparedNotifications, deliver: D, sink: S) -> Self
    where
        D: Fn(&DeliveryIntent, &PreparedNotifications) -> Result<DeliveryOutcome, NotificationError> + Send + 'static,
        S: Fn(&'static str, Result<DeliveryOutcome, NotificationError>) + Send + Sync + 'static,
    {
        Self::spawn_with_outbox(prepared, deliver, sink, None)
    }

    fn spawn_with_outbox<D, S>(prepared: PreparedNotifications, deliver: D, sink: S, outbox: Option<HttpDelivery>) -> Self
    where
        D: Fn(&DeliveryIntent, &PreparedNotifications) -> Result<DeliveryOutcome, NotificationError> + Send + 'static,
        S: Fn(&'static str, Result<DeliveryOutcome, NotificationError>) + Send + Sync + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel::<DeliveryIntent>(MAX_PENDING_NOTIFICATIONS);
        let sink: Arc<DeliverySink> = Arc::new(sink);
        let delivered = sink.clone();
        let pending = outbox.clone();
        let thread = std::thread::Builder::new()
            .name("ceh-notifications".into())
            .spawn(move || {
                loop {
                    if let Some(http) = &pending
                        && let Err(error) = ceh_services::notifications::deliver_pending(http, &prepared)
                    {
                        delivered("outbox", Err(error));
                    }
                    match receiver.recv_timeout(std::time::Duration::from_secs(1)) {
                        Ok(intent) => {
                            let result = if intent.cancellation().current() {
                                deliver(&intent, &prepared)
                            } else {
                                Err(NotificationError::Stale)
                            };
                            delivered(intent.channel(), result);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            if let Some(http) = &pending
                                && let Err(error) = ceh_services::notifications::deliver_pending(http, &prepared)
                            {
                                delivered("outbox", Err(error));
                            }
                            break;
                        }
                    }
                }
            })
            .ok();
        Self { sender: Some(sender), sink, outbox, thread }
    }
    pub fn submit(&self, intents: Vec<DeliveryIntent>) {
        let Some(sender) = &self.sender else { return };
        for intent in intents {
            let channel = intent.channel();
            if let Some(outbox) = &self.outbox {
                match outbox.persist_terminal(&intent) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        (self.sink)(channel, Err(error));
                        continue;
                    }
                }
            }
            if let Err(error) = sender.try_send(intent) {
                let reason = match error {
                    mpsc::TrySendError::Full(_) => NotificationError::Busy,
                    mpsc::TrySendError::Disconnected(_) => NotificationError::Network,
                };
                (self.sink)(channel, Err(reason));
            }
        }
    }
}
impl Drop for NotificationWorker {
    /// Pending alerts are delivered before the worker ends.
    fn drop(&mut self) {
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct LiveSettings {
    pub profile_id: String,
    pub label: String,
    pub province: String,
    pub language: String,
    pub config: Value,
    pub browser: String,
    pub run_id: String,
    /// The service as the person knows it, how they sign in (`certificate`, `movil`, `permanente`) and the profile's
    /// time zone: what a sign-in or stop message says besides the profile and the province. Empty when unknown.
    pub service: String,
    pub access: String,
    pub timezone: String,
}
/// Declared worker first: pending alerts are delivered before the planner cancels its intents.
pub struct LiveNotifications {
    #[cfg(feature = "shell")]
    office_channel: Option<std::sync::Arc<ceh_services::notifications::office_choice::OfficeChannel>>,
    #[cfg(feature = "shell")]
    clave_channel: Option<ceh_services::notifications::clave_prompt::ClaveChannel>,
    worker: NotificationWorker,
    planner: NotificationPlanner,
    settings: LiveSettings,
}
impl LiveNotifications {
    pub fn start<D, S>(settings: LiveSettings, prepared: PreparedNotifications, deliver: D, sink: S) -> Self
    where
        D: Fn(&DeliveryIntent, &PreparedNotifications) -> Result<DeliveryOutcome, NotificationError> + Send + 'static,
        S: Fn(&'static str, Result<DeliveryOutcome, NotificationError>) + Send + Sync + 'static,
    {
        Self::start_with_outbox(settings, prepared, deliver, sink, None)
    }

    pub fn start_with_outbox<D, S>(settings: LiveSettings, prepared: PreparedNotifications, deliver: D, sink: S, outbox: Option<HttpDelivery>) -> Self
    where
        D: Fn(&DeliveryIntent, &PreparedNotifications) -> Result<DeliveryOutcome, NotificationError> + Send + 'static,
        S: Fn(&'static str, Result<DeliveryOutcome, NotificationError>) + Send + Sync + 'static,
    {
        Self {
            #[cfg(feature = "shell")]
            office_channel: ceh_services::notifications::office_choice::OfficeChannel::from_prepared(&prepared, &settings.config).map(std::sync::Arc::new),
            #[cfg(feature = "shell")]
            clave_channel: ceh_services::notifications::clave_prompt::ClaveChannel::from_prepared(&prepared, &settings.config),
            worker: NotificationWorker::spawn_with_outbox(prepared, deliver, sink, outbox),
            planner: NotificationPlanner::default(),
            settings,
        }
    }
    #[cfg(feature = "shell")]
    pub(crate) fn office_selection(&self) -> super::office_selection::OfficeSelection {
        super::office_selection::OfficeSelection::new(self.office_channel.clone(), self.settings.label.clone(), self.settings.language.clone())
    }

    #[cfg(feature = "shell")]
    pub(crate) fn offer_clave(
        &self, step: &ceh_browser::session_driver::NativeStep, browser: &mut ceh_browser::bidi::BidiConnection,
    ) -> Option<ceh_services::notifications::clave_prompt::ClavePrompt> {
        if self.settings.access != "movil" {
            return None;
        }
        let channel = self.clave_channel.as_ref()?;
        let (image, code, expires) = step.clave_prompt(browser)?;
        channel.offer(image, code, expires, self.settings.language.clone())
    }

    /// Feed the current page facts; due alerts go to the worker.
    pub fn observe(&mut self, mut input: NotificationStateInput) {
        input.run_id = self.settings.run_id.clone();
        input.browser = Some(self.settings.browser.clone());
        let known = |value: &String| (!value.is_empty()).then(|| value.clone());
        input.service = input.service.or_else(|| known(&self.settings.service));
        input.access = input.access.or_else(|| known(&self.settings.access));
        if input.at.is_none() {
            input.at = clock_text(&self.settings.timezone);
        }
        let state = notification_state(&input);
        let settings = &self.settings;
        if let Ok(intents) = self.planner.observe(
            &settings.profile_id,
            &settings.label,
            &settings.province,
            &state,
            &settings.language,
            &settings.config,
        ) {
            #[cfg(feature = "shell")]
            let intents = if settings.access == "movil" && self.clave_channel.is_some() {
                intents.into_iter().filter(|intent| {
                    intent.channel() != "telegram" || intent.event()["event"] != "auth"
                }).collect()
            } else {
                intents
            };
            self.worker.submit(intents);
        }
    }
}

/// The time of day in the profile's time zone (Madrid when it is not a known one), as `HH:MM`.
fn clock_text(timezone: &str) -> Option<String> {
    let zone = ceh_core::time::TimeZone::get(timezone);
    let zone = zone.as_ref().unwrap_or(ceh_core::time::TimeZone::madrid());
    crate::current_time().ok().map(|now| zone.to_local_datetime(now).time().to_string())
}
/// The service of a profile as the person knows it.
pub fn service_label(procedure: &str) -> String {
    match procedure {
        "huellas" => "Toma de huellas / TIE",
        "regreso" => "Autorización de regreso",
        _ => "",
    }
    .to_owned()
}
/// How the person signs in, as the notification wording knows it.
pub fn access_label(access_mode: &str, clave_method: &str) -> String {
    match (access_mode, clave_method) {
        ("certificate", _) => "certificate".to_owned(),
        (_, "movil" | "permanente") => clave_method.to_owned(),
        _ => String::new(),
    }
}

/// The page stopped answering the search (every read fails: often a browser window that waits for a person, such as
/// a certificate choice). After a minute the person is called once; the next answer ends the call.
#[derive(Default)]
pub struct UnresponsiveWatch {
    since: Option<u64>,
    alerted: bool,
}
impl UnresponsiveWatch {
    pub const ALERT_AFTER_MS: u64 = 60_000;
    /// A failed read at `now_ms`: the seconds of silence when the alert is due now, once per silence.
    pub fn failed(&mut self, now_ms: u64) -> Option<u64> {
        let since = *self.since.get_or_insert(now_ms);
        let silent = now_ms.saturating_sub(since);
        if self.alerted || silent < Self::ALERT_AFTER_MS {
            return None;
        }
        self.alerted = true;
        Some(silent / 1000)
    }
    /// The page answered: whether an alert was raised for this silence (and must now be ended).
    pub fn answered(&mut self) -> bool {
        self.since = None;
        std::mem::take(&mut self.alerted)
    }
}

/// How long the search has waited on one page for a person: counted from the first look at that page, started
/// again on another page and after any break (times are the search's own clock, in milliseconds).
#[derive(Default)]
pub struct HoldWatch {
    since: Option<(String, u64)>,
}
impl HoldWatch {
    /// `holding`: the page waits for a person. Returns the seconds waited so far, `None` when it is not waiting.
    pub fn update(&mut self, document: &str, holding: bool, now_ms: u64) -> Option<u64> {
        if !holding {
            self.since = None;
            return None;
        }
        match &self.since {
            Some((known, at)) if known == document => Some(now_ms.saturating_sub(*at) / 1000),
            _ => {
                self.since = Some((document.to_owned(), now_ms));
                Some(0)
            }
        }
    }
}
