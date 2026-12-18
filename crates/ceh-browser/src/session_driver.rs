//! Trusted worker-side integration of observed documents, core effects and native actions.
//! No UI scripts/selectors or raw page/profile data are returned.
use crate::{BrowserError, DispatchGate, bidi::BidiConnection, observer::PageObserver};
use ceh_core::{
    booking::{BookingTarget, PublicBookingDetails},
    control::{ControlMode, ControlSnapshot},
    flow::{AuthenticationMode, ClaveMethod, FlowEffect, FlowEngine, PageFacts},
    model::*,
    profiles::ProfileDraft,
    timings::{AssistTimings,TimingKind},
    preparation::{SessionPreparation,PreparationDecision},
};
use std::time::{Duration, Instant};
/// A start wait may end early only when the page's network has been silent this long: the protection script sends
/// its last request about a second after the page shows, and nothing follows it.
const READY_QUIET: Duration = Duration::from_millis(1200);
/// Independent unit samples are supplied by the runtime; the policy stays deterministic.
#[derive(Clone,Copy)]
pub struct SessionSamples{pub first_bootstrap:f64,pub second_bootstrap:f64,pub reload:f64,pub contact_typing:f64,pub typing:f64}
impl Default for SessionSamples{fn default()->Self{Self{first_bootstrap:0.5,second_bootstrap:0.5,reload:0.5,contact_typing:0.5,typing:0.5}}}
#[derive(Clone)]
pub struct ActionReceipt {
    pub document: DocumentId,
    pub action: ActionKind,
    pub outcome: DispatchOutcome,
}
pub struct DriverUpdate {
    pub preparing: bool,
    pub observation: Observation,
    pub effects: Vec<FlowEffect>,
    pub control: ControlSnapshot,
    pub offices: Vec<String>,
    pub details: PublicBookingDetails,
    /// The booking page is a calendar: a CAPTCHA reply books a day there, and the app picks the time.
    pub calendar: bool,
    pub receipts: Vec<ActionReceipt>,
    pub applicant_prepared: bool,
    /// Where the flow is and what the page looked like, as names, flags and counts (`report_state`).
    pub report: serde_json::Value,
}
/// Linear native plan: only the driver can create it, and it is consumed once.
/// Public metadata may be published before any action or bounded enrichment.
pub struct NativeStep {
    page: crate::observer::ObservedPage,
    recovery: Option<crate::recovery_controls::RecoveryRead>,
    update: DriverUpdate,
    now: u64,
    preparation_reload: bool,
    planned_at: Instant,
}
impl NativeStep {
    /// Words of visible text on the observed page (sets how long a person reads before acting).
    pub fn visible_words(&self) -> usize {
        self.page.page.snapshot.frames.first().map_or(0, |f| f.text.split_whitespace().count())
    }
    /// The whole page this automatic step read (HTML with field values, and a screenshot when asked).
    pub fn diagnostic_page(&self, connection: &mut BidiConnection, screenshot: bool) -> Option<crate::evidence::PageEvidence> {
        if self.update.control.mode() != ControlMode::Automatic || !self.page.page.snapshot.official {
            return None;
        }
        let page = crate::evidence::read_page(connection, self.context()?, screenshot)?;
        // The read must still be the observed document: a page that moved on is not this step's page.
        let current = crate::dom::read_document(connection, self.context()?, "manual").ok()?;
        (current.realm == self.update.observation.document && current.snapshot.official).then_some(page)
    }
    /// The block / rate-limit page itself (the ordinary screenshots only cover the entry forms).
    pub fn block_image(&self, connection: &mut BidiConnection) -> Option<Vec<u8>> {
        if !matches!(self.update.observation.kind, PageKind::Blocked | PageKind::RateLimited) {
            return None;
        }
        self.capture(connection)
    }
    /// The browsing context of the page this step read.
    pub fn context(&self) -> Option<&str> {
        self.page.page.sources.first().map(|source| source.context.as_str())
    }
    fn capture(&self, connection: &mut BidiConnection) -> Option<Vec<u8>> {
        use base64::Engine;
        if self.update.control.mode() != ControlMode::Automatic || !self.page.page.snapshot.official
            || self.page.page.sources.len() != 1
        {
            return None;
        }
        let source = self.page.page.sources.first()?;
        let result = connection.call("browsingContext.captureScreenshot", serde_json::json!({
            "context":source.context, "origin":"viewport", "format":{"type":"image/png"}
        })).ok()?;
        let encoded = result["data"].as_str().filter(|data| data.len() <= 4 * 1024 * 1024)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let current = crate::dom::read_document(connection, &source.context, "manual").ok()?;
        (current.realm == source.realm && current.snapshot.official).then_some(bytes)
    }

    /// Which block phrase the entry frame's text holds (the name only; the text stays in the browser).
    pub fn block_marker(&self) -> Option<&'static str> {
        self.page.page.snapshot.frames.first().and_then(|frame| ceh_core::recognition::block_marker(&frame.text))
    }
    pub fn clave_prompt(&self, connection: &mut BidiConnection) -> Option<(String, String, Instant)> {
        if self.update.observation.kind != PageKind::AuthWait {
            return None;
        }
        let reply = connection.call_before("script.callFunction", serde_json::json!({
            "target":{"realm":self.update.observation.document.as_str()},
            "functionDeclaration":include_str!("interaction/clave-prompt.js"),
            "awaitPromise":false
        }), Instant::now() + Duration::from_millis(750)).ok()?;
        let raw = reply["result"]["value"].as_str().filter(|raw| raw.len() <= 132 * 1024)?;
        let value: serde_json::Value = serde_json::from_str(raw).ok()?;
        let seconds = value["seconds"].as_u64().filter(|seconds| (8..=300).contains(seconds))?;
        Some((value["image"].as_str()?.to_owned(), value["code"].as_str()?.to_owned(),
            Instant::now() + Duration::from_secs(seconds - 2)))
    }

    pub fn update(&self) -> &DriverUpdate {
        &self.update
    }
}
/// The shared id of the element a booking script returned, when it returned one.
fn returned_node(reply: &serde_json::Value) -> Option<&str> {
    (reply["result"]["type"] == "node").then(|| reply["result"]["sharedId"].as_str()).flatten()
        .filter(|shared| !shared.is_empty() && shared.len() <= 1024)
}

/// How long a day pressed on the calendar may take to show its free times.
const CALENDAR_RELOAD: Duration = Duration::from_secs(5);

/// How long the app looks for "Siguiente" or the reserve dialog before it leaves that click to the person.
const HAND_OVER_AFTER: Duration = Duration::from_secs(8);

/// How a CAPTCHA reply from Telegram ended on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookingSubmit {
    /// Sent through "Confirmar" (or, in a test build, filled up to it).
    Applied,
    /// The code is typed but the page did not offer this button (or the review boxes): the person finishes by hand.
    Unclicked(&'static str),
    /// Nothing more to say: a refused or reloaded page, a cancelled search or a click that did not go through.
    Failed,
    /// The code is typed, but the day pressed on the calendar has no free time left.
    DayEmpty,
}

/// The slot or day a booking script is asked about, as `booking-captcha.js` reads it.
fn target_payload(target: &BookingTarget) -> serde_json::Value {
    match target {
        BookingTarget::Slot(offer) => serde_json::json!({"date":offer.date,"time":offer.time}),
        BookingTarget::Day(day) => serde_json::json!({"date":day,"time":null,"day":true}),
    }
}

/// The reasons `booking-submit.js` gives for not naming an element, as fixed stage names for the report.
fn submit_refusal(value: &str) -> Option<&'static str> {
    const REASONS: &[&str] = &[
        "foreign_origin", "no_form", "slot_ambiguous", "code_empty", "form_action_changed",
        "no_calendar_cell", "slot_mismatch", "no_next_button", "next_hidden", "no_reserve_dialog",
        "reserve_title_changed", "no_yes_button", "yes_hidden", "not_review_page", "review_slot_mismatch",
        "no_confirm_box", "box_hidden", "box_unchecked", "no_confirm_button", "confirm_hidden", "target_unread",
    ];
    REASONS.iter().copied().find(|reason| *reason == value)
}

/// A ticked radio answers with its id ("#cita1"), remembered for the submit; `None` when it is not ticked.
fn ticked_radio(reply: &serde_json::Value) -> Option<Option<String>> {
    let id = reply["result"]["value"].as_str()?.strip_prefix('#')?;
    Some(Some(id).filter(|id| !id.is_empty() && id.len() <= 64).map(str::to_owned))
}

fn booking_slot_script(script: &str) -> String {
    format!("raw => ({script})(raw, ({}))", include_str!("observation/booking-calendar-slot.js"))
}

/// A requested fresh pass only runs where the app may navigate: the official site, never a captcha or
/// booking screen (the person owns those) nor a provider page such as Cl@ve. Elsewhere it is dropped
/// instead of failing the whole search.
fn fresh_pass_applicable(official: bool, kind: PageKind) -> bool {
    official && !matches!(kind, PageKind::Captcha | PageKind::Booking)
}
/// A short-lived choice bound to one recognized document and all its public office labels.
#[derive(Clone, PartialEq, Eq)]
pub struct OfficeOffer {
    document: DocumentId,
    session: SessionId,
    epoch: u64,
    offices: Vec<String>,
}
impl OfficeOffer {
    pub fn from_update(update: &DriverUpdate) -> Option<Self> {
        (update.control.mode() == ControlMode::Automatic
            && update.observation.kind == PageKind::Office
            && update.offices.len() > 1
            && update.offices.iter().collect::<std::collections::BTreeSet<_>>().len() == update.offices.len())
            .then(|| Self {
                document: update.observation.document.clone(),
                session: update.control.session().clone(),
                epoch: update.control.epoch(),
                offices: update.offices.clone(),
            })
    }

    pub fn labels(&self) -> &[String] {
        &self.offices
    }

    fn choose(self, index: usize) -> Option<OfficeChoice> {
        let label = self.offices.get(index)?.clone();
        Some(OfficeChoice { offer: self, label })
    }

    fn applies(&self, control: &ControlSnapshot, document: &DocumentId, offices: &[String]) -> bool {
        control.mode() == ControlMode::Automatic && self.session == *control.session()
            && self.epoch == control.epoch() && self.document == *document && self.offices == offices
    }
}

struct OfficeChoice {
    offer: OfficeOffer,
    label: String,
}

pub struct SessionDriver {
    flow: FlowEngine,
    observer: PageObserver,
    gate: DispatchGate,
    profile: ProfileDraft,
    timings: AssistTimings,
    last: Option<ActionKind>,
    pending: Option<(DocumentId, ActionKind)>,
    office: Option<String>,
    office_choice: Option<OfficeChoice>,
    stale_office_choice: Option<DocumentId>,
    cancelled_preactions: Vec<(DocumentGuard, ActionKind)>,
    preparation:SessionPreparation,
    contact_typing_ms:f64,
    typing_ms:f64,
    appointment_ready_at: Option<u64>,
    confirm_appointment_round: bool,
    applicant_banner_reload_seconds: Option<u32>,
    fresh_pass_requested: bool,
    /// The id of the radio the app ticked for the slot chosen in Telegram; the submit checks that one is still ticked.
    booking_radio: Option<String>,
}
/// What the driver remembers of the previous action after a navigation recovery (Python `recover`): a
/// recovery GET clears `last_action`/`pending_action`; a reload keeps the action it repeats, so the next
/// server error still sees the availability search and reloads again instead of holding.
pub fn recovery_memory(
    action: ceh_core::recovery::RecoveryAction,
    last: Option<ActionKind>,
    pending: Option<(DocumentId, ActionKind)>,
) -> (Option<ActionKind>, Option<(DocumentId, ActionKind)>) {
    if action == ceh_core::recovery::RecoveryAction::Reload {
        (last.or(pending.map(|(_, kind)| kind)), None)
    } else {
        (None, None)
    }
}
impl SessionDriver {
    pub fn new(
        context: &str,
        session: SessionId,
        profile: ProfileDraft,
        timings: AssistTimings,
        gate: DispatchGate,
    ) -> Result<Self, BrowserError> {
        Self::with_samples(context,session,profile,timings,gate,SessionSamples::default())
    }
    pub fn with_samples(context:&str,session:SessionId,profile:ProfileDraft,timings:AssistTimings,gate:DispatchGate,samples:SessionSamples)->Result<Self,BrowserError>{
        let sampled=|kind,unit|timings.sample(kind,unit).map_err(|_|BrowserError::Unsupported);
        let preparation=SessionPreparation::new((sampled(TimingKind::Bootstrap,samples.first_bootstrap)?*1000.).ceil() as u64,(sampled(TimingKind::Bootstrap,samples.second_bootstrap)?*1000.).ceil() as u64,(timings.navigation_seconds()*1000.).ceil() as u64).map_err(|_|BrowserError::Unsupported)?.without_reload();
        let reload_sample=sampled(TimingKind::Reload,samples.reload)?;
        let contact_typing_ms=sampled(TimingKind::ContactTyping,samples.contact_typing)?;
        let typing_ms=sampled(TimingKind::Typing,samples.typing)?;
        let options = SearchOptions {
            no_slots_mode: match profile.no_slots_mode.as_str() {
                "salir" => NoSlotsMode::Salir,
                "reload" => NoSlotsMode::Reload,
                "repeat" => NoSlotsMode::Repeat,
                _ => return Err(BrowserError::Unsupported),
            },
            applicant_no_slots_mode: match profile.applicant_no_slots_mode.as_str() {
                "wait" => ApplicantNoSlotsMode::Wait,
                "continue" => ApplicantNoSlotsMode::Continue,
                _ => return Err(BrowserError::Unsupported),
            },
        };
        let flow = FlowEngine::with_timings(
            session,
            options,
            timings.clone(),
            reload_sample,
        )
        .map_err(|_| BrowserError::Unsupported)?;
        let observer = PageObserver::new(context).map_err(|_| BrowserError::NoObservation)?;
        Ok(Self {
            flow,
            observer,
            gate,
            profile,
            timings,
            last: None,
            pending: None,
            office: None,
            office_choice: None,
            stale_office_choice: None,
            cancelled_preactions: Vec::new(),
            preparation,
            contact_typing_ms,
            typing_ms,
            appointment_ready_at: None,
            confirm_appointment_round: false,
            applicant_banner_reload_seconds: None,
            fresh_pass_requested: false,
            booking_radio: None,
        })
    }
    pub fn ingest(&mut self, event: &serde_json::Value) -> Result<(), BrowserError> {
        self.observer
            .ingest(event)
            .map_err(|_| BrowserError::NoObservation)
    }
    pub fn set_passive_diagnostics(&mut self, enabled: bool) -> Result<(), BrowserError> {
        self.observer.set_passive_collection(enabled).map_err(|_| BrowserError::NoObservation)
    }

    pub fn set_network_journal(&mut self, wall: Option<Box<dyn Fn(Option<i64>) -> String + Send>>) {
        self.observer.set_network_journal(wall);
    }
    pub fn take_network_meta(&mut self) -> Vec<serde_json::Value> {
        self.observer.take_network_meta()
    }
    pub fn take_network_rows(&mut self) -> Vec<serde_json::Value> {
        self.observer.take_network_rows()
    }
    pub fn take_diagnostic_responses(&mut self) -> crate::passive::ResponseBatch {
        self.observer.take_responses()
    }

    pub fn control(&self) -> ControlSnapshot {
        self.flow.control()
    }
    pub fn pause(&mut self, now: u64) -> Result<ControlSnapshot, BrowserError> {
        let mut preparation=self.preparation.clone();preparation.pause(now).map_err(|_|BrowserError::InvalidControl)?;
        let snapshot = self
            .flow
            .pause(now)
            .map_err(|_| BrowserError::ManualOwnership)?;
        self.gate.apply_control(&snapshot)?;
        self.preparation=preparation;
        for (guard, action) in self.cancelled_preactions.drain(..) {
            let _ = self.flow.cancel_unpublished_pre_action(&guard, action);
        }
        Ok(snapshot)
    }
    pub fn resume(&mut self, now: u64) -> Result<ControlSnapshot, BrowserError> {
        let mut preparation=self.preparation.clone();preparation.resume(now).map_err(|_|BrowserError::InvalidControl)?;
        let snapshot = self
            .flow
            .resume(now)
            .map_err(|_| BrowserError::ManualOwnership)?;
        self.gate.apply_control(&snapshot)?;
        self.preparation=preparation;
        Ok(snapshot)
    }
    pub fn request_office_choice(&mut self, offer: OfficeOffer, index: usize) {
        if self.office_choice.is_none() {
            self.office_choice = offer.choose(index);
        }
    }

    /// Only native observations / trusted fixtures call this; never expose it to IPC.
    pub fn accept_observation(
        &mut self,
        observation: Observation,
        facts: PageFacts,
        now: u64,
    ) -> Result<Vec<FlowEffect>, BrowserError> {
        let effects = self
            .flow
            .observe_with_facts(observation, facts, now)
            .map_err(|_| BrowserError::InvalidControl)?;
        self.gate.apply_control(&self.flow.control())?;
        Ok(effects)
    }
    pub fn tick(
        &mut self,
        connection: &mut BidiConnection,
        now: u64,
    ) -> Result<DriverUpdate, BrowserError> {
        let step = self.plan(connection, now)?;
        self.execute(connection, step)
    }
    /// Apply saved profile timings to the running session. The one-time bootstrap pauses are not repeated.
    pub fn apply_timings(&mut self, timings: AssistTimings, samples: SessionSamples) -> Result<(), BrowserError> {
        let sampled = |kind, unit| timings.sample(kind, unit).map_err(|_| BrowserError::Unsupported);
        let reload_sample = sampled(TimingKind::Reload, samples.reload)?;
        let contact_typing_ms = sampled(TimingKind::ContactTyping, samples.contact_typing)?;
        let typing_ms = sampled(TimingKind::Typing, samples.typing)?;
        self.flow
            .apply_timings(timings.clone(), reload_sample)
            .map_err(|_| BrowserError::Unsupported)?;
        self.contact_typing_ms = contact_typing_ms;
        self.typing_ms = typing_ms;
        self.timings = timings;
        Ok(())
    }
    /// Supply independent random units for the next new refresh/recovery wait. Existing waits are unchanged.
    pub fn sample_waits(&mut self, reload_unit: f64, jitter_unit: f64) -> Result<(), BrowserError> {
        if !jitter_unit.is_finite() || !(0.0..=1.0).contains(&jitter_unit) { return Err(BrowserError::Unsupported); }
        let reload = self.timings.sample(TimingKind::Reload, reload_unit).map_err(|_|BrowserError::Unsupported)?;
        let [low,high] = self.timings.recovery_jitter_seconds();
        self.flow.set_wait_samples(reload, low + (high-low)*jitter_unit).map_err(|_|BrowserError::Unsupported)
    }
    /// Ask for a new pass from the entry page (Try now). It replaces the next planned step when the
    /// automation owns an official, non-captcha page; on any other page the request is dropped.
    /// Recovery counters that outlive a browser session (blocked streak, 429 reload penalty).
    pub fn recovery_carry(&self) -> ceh_core::flow::RecoveryCarry {
        self.flow.recovery_carry()
    }
    pub fn apply_recovery_carry(&mut self, carry: ceh_core::flow::RecoveryCarry) {
        self.flow.apply_carry(carry);
    }
    pub fn idle_motion(&mut self, connection: &mut BidiConnection, context: &str, seed: u64) -> Option<u64> {
        connection.idle_motion(self.flow.control().mode(), context, seed)
    }
    pub fn request_fresh_pass(&mut self) {
        self.fresh_pass_requested = true;
    }
    pub fn set_appointment_schedule(&mut self, deadline: u64, confirm_round: bool) {
        self.appointment_ready_at = Some(deadline);
        self.confirm_appointment_round = confirm_round;
    }
    pub fn set_banner_reload_delay(&mut self, delay: Option<u32>) {
        self.applicant_banner_reload_seconds = delay;
    }
    pub fn booking_search_resumed(&mut self, connection: &mut BidiConnection) -> bool {
        self.observer.observe(connection, &self.profile.fill_mode).is_ok_and(|page| {
            page.page.snapshot.official && matches!(page.observation.kind, PageKind::Province | PageKind::Procedure)
        })
    }

    pub fn booking_document_is_current(&mut self, connection: &mut BidiConnection, document: &str) -> bool {
        self.observer.observe(connection, &self.profile.fill_mode).is_ok_and(|page| {
            page.page.snapshot.official && page.observation.kind == ceh_core::model::PageKind::Booking
                && page.observation.document.as_str() == document
        })
    }

    /// Calendar links reserve the slot, so a selection only resolves the live cell until a CAPTCHA reply.
    pub fn select_booking_slot(
        &mut self, connection: &mut BidiConnection, context: &str, document: &str,
        offer: &ceh_core::booking::Offer, expires: Instant, current: impl Fn() -> bool,
    ) -> bool {
        self.booking_radio = None;
        self.select_booking_radio(connection, context, document, offer, expires, &current)
            || (current() && self.booking_captcha(connection, document, &BookingTarget::Slot(offer.clone()), expires).is_some())
    }

    /// Apply an explicit Telegram choice to the recognized radio form without submitting it.
    fn select_booking_radio(
        &mut self,
        connection: &mut BidiConnection,
        context: &str,
        document: &str,
        offer: &ceh_core::booking::Offer,
        expires: Instant,
        current: impl Fn() -> bool,
    ) -> bool {
        if Instant::now() >= expires || !current() {
            return false;
        }
        let Ok(page) = self.observer.observe(connection, &self.profile.fill_mode) else {
            return false;
        };
        if !page.page.snapshot.official || page.observation.kind != PageKind::Booking
            || page.observation.document.as_str() != document || !current()
        {
            return false;
        }
        let Some(source) = page.page.sources.get(page.recognition.source_frame) else {
            return false;
        };
        // Each read gets its own short window: the check after the click comes after the reading pause and
        // the cursor's path, so a window taken before them would already be over.
        let probe = |connection: &mut BidiConnection, verify| {
            let remaining = expires.checked_duration_since(Instant::now())?.min(Duration::from_millis(750));
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
            let deadline = Instant::now() + remaining;
            let payload = serde_json::json!({
                "date":offer.date,"time":offer.time,"expires":(now + remaining).as_millis(),"verify":verify
            });
            connection.call_before("script.callFunction", serde_json::json!({
                "target":{"realm":source.realm.as_str()},
                "functionDeclaration":include_str!("observation/select-booking-radio.js"),
                "arguments":[{"type":"string","value":payload.to_string()}],
                "awaitPromise":false
            }), deadline).ok().filter(|reply| reply["type"] == "success")
        };
        let Some(target) = probe(connection, false) else {
            return false;
        };
        if let Some(id) = ticked_radio(&target) {
            self.booking_radio = id;
            return true;
        }
        let Some(radio) = returned_node(&target).map(str::to_owned) else {
            return false;
        };
        if source.context != context || !current() {
            return false;
        }
        self.think();
        crate::trusted_input::person_click(connection, &source.context, &source.realm, &radio, 1.0)
            && probe(connection, true).and_then(|reply| ticked_radio(&reply)).is_some_and(|id| {
                self.booking_radio = id;
                true
            })
    }

    pub fn booking_recovery(
        &mut self, connection: &mut BidiConnection, deadline: Instant,
    ) -> Option<ceh_core::booking::BookingRecovery> {
        use ceh_core::booking::{BookingRecovery, BookingRecoveryStatus};
        if Instant::now() >= deadline {
            return None;
        }
        let page = self.observer.observe(connection, &self.profile.fill_mode).ok()?;
        if !page.page.snapshot.official {
            return None;
        }
        let status = match page.observation.kind {
            PageKind::Expired => BookingRecoveryStatus::Expired,
            PageKind::Blocked | PageKind::RateLimited => BookingRecoveryStatus::Blocked,
            PageKind::RequestNoSlots | PageKind::RequestNoSlotsRestart | PageKind::PostContactNoSlots => BookingRecoveryStatus::Unavailable,
            PageKind::Booking => {
                let source = page.page.sources.get(page.recognition.source_frame)?;
                let response = connection.call_before("script.callFunction", serde_json::json!({
                    "target":{"realm":source.realm.as_str()},
                    "functionDeclaration":include_str!("observation/booking-captcha-rejection.js"),
                    "awaitPromise":false
                }), deadline).ok()?;
                let raw = response["result"]["value"].as_str().filter(|value| value.len() <= 132 * 1024)?;
                let checked: serde_json::Value = serde_json::from_str(raw).ok()?;
                let image = checked["image"].as_str().filter(|value| value.starts_with("data:image/png;base64,"))?.to_owned();
                let rejected = checked["rejected"].as_bool()?;
                let details = crate::public_details::read_booking(connection, &page, self.office.as_deref()).ok()?;
                BookingRecoveryStatus::CaptchaRefreshed { details, image, rejected }
            }
            _ => return None,
        };
        Some(BookingRecovery { document: page.observation.document.as_str().to_owned(), status })
    }

    pub fn booking_confirmation(
        connection: &mut BidiConnection, context: &str, deadline: Instant,
    ) -> Option<String> {
        let reply = connection.call_before("script.callFunction", serde_json::json!({
            "target":{"context":context,"sandbox":"ceh"},
            "functionDeclaration":include_str!("observation/booking-confirmation.js"),
            "awaitPromise":false
        }), deadline).ok()?;
        reply["result"]["value"].as_str().filter(|value| {
            (5..=64).contains(&value.len()) && value.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        }).map(str::to_owned)
    }

    pub fn booking_captcha(
        &mut self, connection: &mut BidiConnection, document: &str, target: &BookingTarget, deadline: Instant,
    ) -> Option<String> {
        self.captcha_facts(connection, document, target, deadline)?
            .get("image")?.as_str().map(str::to_owned)
    }

    /// While the CAPTCHA waits in Telegram on a calendar page, the cursor goes to rest over its field (no press, no
    /// scroll), so that the click into it, once the code arrives, is short. Returns whether it moved.
    pub fn approach_captcha_field(&mut self, connection: &mut BidiConnection, context: &str, document: &str, deadline: Instant) -> bool {
        let Ok(realm) = ceh_core::model::DocumentId::new(document) else { return false };
        let field = connection.call_before("script.callFunction", serde_json::json!({
            "target":{"realm":document},"awaitPromise":false,
            "functionDeclaration":"() => document.querySelector('#comp19_captcha input#captcha')"
        }), deadline).ok();
        field.as_ref().and_then(returned_node)
            .is_some_and(|field| crate::trusted_input::person_hover(connection, context, &realm, field))
    }

    fn captcha_facts(
        &mut self, connection: &mut BidiConnection, document: &str, target: &BookingTarget, deadline: Instant,
    ) -> Option<serde_json::Value> {
        if Instant::now() >= deadline {
            return None;
        }
        let page = self.observer.observe(connection, &self.profile.fill_mode).ok()?;
        if !page.page.snapshot.official || page.observation.kind != PageKind::Booking
            || page.observation.document.as_str() != document
        {
            return None;
        }
        let source = page.page.sources.get(page.recognition.source_frame)?;
        if source.context != page.page.sources.first()?.context {
            return None;
        }
        let result = connection.call_before("script.callFunction", serde_json::json!({
            "target":{"realm":source.realm.as_str()},
            "functionDeclaration":booking_slot_script(include_str!("observation/booking-captcha.js")),
            "arguments":[{"type":"string","value":target_payload(target).to_string()}],
            "awaitPromise":false
        }), deadline).ok()?;
        let value: serde_json::Value = serde_json::from_str(result["result"]["value"].as_str().filter(|s| s.len() <= 132 * 1024)?).ok()?;
        let requested = target_payload(target);
        (value["date"] == requested["date"] && value["time"] == requested["time"]).then_some(value)
    }

    /// Presses the day on the calendar, so the site reads its free times again, and picks one of them: the chosen
    /// time with the number of free ones, `Some(Err(day))` when the pressed day has none left (an empty day: no day
    /// of the table has any), `None` when the page could not be read or the search ended. `day` `None`: the first
    /// day of the table with a free time. Where the site does not reload the table, the free times it already shows
    /// are used.
    #[allow(clippy::too_many_arguments)]
    fn open_calendar_day(
        &self, connection: &mut BidiConnection, context: &str, document: &str, day: Option<&str>, deadline: Instant,
        current: &impl Fn() -> bool, progress: &mut impl FnMut(&'static str),
    ) -> Option<Result<(ceh_core::booking::Offer, usize), String>> {
        use serde_json::json;
        // Read-only probes polled while the day loads: one that does not answer in time leaves the connection usable.
        let call = |connection: &mut BidiConnection, payload: serde_json::Value| {
            connection.call_or_abandon("script.callFunction", json!({
                "target":{"realm":document},"awaitPromise":false,
                "functionDeclaration":include_str!("observation/booking-calendar-day.js"),
                "arguments":[{"type":"string","value":payload.to_string()}]
            }), (Instant::now() + Duration::from_secs(2)).min(deadline)).ok()
        };
        let free = |connection: &mut BidiConnection, day: Option<&str>| -> Option<(String, Vec<String>)> {
            let reply = call(connection, json!({"phase":"free","date":day}))?;
            let value: serde_json::Value = serde_json::from_str(reply["result"]["value"].as_str()?).ok()?;
            let times: Vec<String> = value["times"].as_array()?.iter().filter_map(|time| time.as_str().map(str::to_owned)).collect();
            // No day with a free time comes without a date.
            let date = if times.is_empty() { value["date"].as_str().unwrap_or_default() } else { value["date"].as_str()? };
            Some((date.to_owned(), times))
        };
        // The day to press: the one asked for, or the first one the table shows free times for.
        let press = match day {
            Some(day) => day.to_owned(),
            None => match free(connection, None)? {
                (date, times) if !times.is_empty() => date,
                _ => return Some(Err(String::new())),
            },
        };
        let table = |connection: &mut BidiConnection| call(connection, json!({"phase":"table"}))
            .and_then(|reply| returned_node(&reply).map(str::to_owned));
        let before = table(connection);
        let link = call(connection, json!({"phase":"day","date":press})).and_then(|reply| returned_node(&reply).map(str::to_owned));
        let Ok(realm) = ceh_core::model::DocumentId::new(document) else { return None };
        if let Some(link) = link {
            // The code is typed and the person already knows the day: the press follows at once, in a hurry.
            let still = || current() && Instant::now() < deadline;
            if !still() || !crate::trusted_input::person_click_while(connection, context, &realm, &link, ceh_core::input::HURRIED_PACE, still) {
                return None;
            }
            progress("calendar_day_pressed");
            // The site hides the table while it loads the day and then shows a new one.
            let until = (Instant::now() + CALENDAR_RELOAD).min(deadline);
            let reloaded = loop {
                let now = table(connection);
                if now.is_some() && now != before {
                    break true;
                }
                if !current() || Instant::now() >= until {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            progress(if reloaded { "calendar_day_reloaded" } else { "calendar_day_not_reloaded" });
        } else {
            progress("calendar_day_absent");
        }
        if !current() {
            return None;
        }
        // The day that was pressed, also for "any day": its free times are the ones the site has just given.
        let (date, times) = free(connection, Some(&press))?;
        let unit = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_or(0.5, |time| f64::from(time.subsec_nanos() % 1_000_000) / 1_000_000.0);
        let Some(index) = ceh_core::booking::choose_free_slot(times.len(), unit) else { return Some(Err(press)) };
        let count = times.len();
        Some(Ok((ceh_core::booking::Offer { date, time: times.into_iter().nth(index)? }, count)))
    }

    /// The pause of a person who reads the page before the next click: the profile's delay between actions.
    fn think(&self) {
        let [low, high] = self.timings.action_delay_seconds();
        let unit = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_or(0.5, |time| f64::from(time.subsec_nanos() % 1_000_000) / 1_000_000.0);
        std::thread::sleep(Duration::from_secs_f64((low + (high - low) * unit).max(0.0)));
    }

    /// Apply the explicitly authorized Telegram reply to its exact slot and challenge.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_booking_captcha(
        &mut self, connection: &mut BidiConnection, context: &str, document: &str,
        target: &BookingTarget, image: &str, code: &str, deadline: Instant, current: impl Fn() -> bool,
        mut progress: impl FnMut(&'static str), mut chosen: impl FnMut(Result<(&ceh_core::booking::Offer, usize), &str>),
    ) -> BookingSubmit {
        use serde_json::json;
        use BookingSubmit::{Applied, DayEmpty, Failed, Unclicked};
        if !(1..=16).contains(&code.len()) || !code.bytes().all(|c| c.is_ascii_alphanumeric()) || !current() {
            return Failed;
        }
        let Some(facts) = self.captcha_facts(connection, document, target, deadline) else { return Failed };
        if facts["image"] != image {
            return Failed;
        }
        let Ok(realm) = ceh_core::model::DocumentId::new(document) else { return Failed };
        // On a calendar page other bookers race for the same free times: the cursor moves as fast as a person's
        // in a hurry, and only the free time itself is read before its click.
        let hurried = matches!(target, BookingTarget::Day(_));
        let pace = if hurried { ceh_core::input::HURRIED_PACE } else { 1.0 };
        if facts["focused"] != true {
            // A person clicks into the field: the wheel brings it into view and the cursor travels to it.
            let field = connection.call_before("script.callFunction", json!({
                "target":{"realm":document},"awaitPromise":false,
                "functionDeclaration":"() => document.querySelector('#comp19_captcha input#captcha')"
            }), deadline).ok();
            let Some(field) = field.as_ref().and_then(returned_node).map(str::to_owned) else { return Failed };
            self.think();
            if !current() || !crate::trusted_input::person_click(connection, context, &realm, &field, pace) {
                return Failed;
            }
        }
        let Some(mut facts) = self.captcha_facts(connection, document, target, deadline) else { return Failed };
        if facts["empty"] != true && facts["focused"] == true && current() {
            // After a wrong code the site shows the page again with that code still in the field: a person
            // selects it and deletes it before typing the new one.
            if !crate::trusted_input::person_clear(connection, context) {
                return Failed;
            }
            let Some(cleared) = self.captcha_facts(connection, document, target, deadline) else { return Failed };
            facts = cleared;
        }
        if facts["image"] != image || facts["empty"] != true || facts["focused"] != true || !current() {
            return Failed;
        }
        progress("challenge_verified");
        // Typed in the profile's rhythm: a person copies a CAPTCHA no faster than a name.
        if !crate::trusted_input::person_type(connection, context, code, self.typing_ms.round() as u64) {
            return Failed;
        }
        progress("code_input_dispatched");
        // On a calendar page the time is picked now, from the free times the site gives for the day just pressed.
        let picked;
        let offer = match target {
            BookingTarget::Slot(offer) => offer,
            BookingTarget::Day(day) => {
                match self.open_calendar_day(connection, context, document, day.as_deref(), deadline, &current, &mut progress) {
                    Some(Ok((offer, free))) => {
                        chosen(Ok((&offer, free)));
                        picked = offer;
                        &picked
                    }
                    Some(Err(empty)) if current() => {
                        progress("calendar_day_empty");
                        chosen(Err(&empty));
                        return DayEmpty;
                    }
                    _ => return Failed,
                }
            }
        };
        // Why the page last refused a phase: the stage recorded when the wait for that phase runs out.
        let refused = std::cell::Cell::new("target_unread");
        let radio = self.booking_radio.clone();
        // The element a phase names on the current page (or "checked" for a ticked review), while it is current.
        let target = |connection: &mut BidiConnection, phase: &str, realm: Option<&str>| {
            if !current() || Instant::now() >= deadline {
                return None;
            }
            refused.set("target_unread");
            let target = realm.map_or_else(|| json!({"context":context,"sandbox":"ceh"}), |realm| json!({"realm":realm}));
            let payload = json!({"phase":phase,"date":offer.date,"time":offer.time,"radio":radio});
            let reply = connection.call_before("script.callFunction", json!({
                "target":target,"awaitPromise":false,
                "functionDeclaration":booking_slot_script(include_str!("observation/booking-submit.js")),
                "arguments":[{"type":"string","value":payload.to_string()}]
            }), (Instant::now() + Duration::from_secs(2)).min(deadline)).ok()?;
            let seen = reply["realm"].as_str()?.to_owned();
            let value = reply["result"]["value"].as_str();
            if let Some(reason) = value.and_then(submit_refusal) {
                refused.set(reason);
            }
            let found = returned_node(&reply).map(str::to_owned)
                .or_else(|| value.filter(|value| *value == "checked").map(str::to_owned))?;
            Some((seen, found))
        };
        let wait_target = |connection: &mut BidiConnection, phase, realm, until: Instant| {
            while current() && Instant::now() < until.min(deadline) {
                if let Some(found) = target(connection, phase, realm) {
                    return Some(found);
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            None
        };
        // A person reads what the page shows before a click, unless they are only answering what they just asked
        // for (`read` false).
        let click = |connection: &mut BidiConnection, realm: &str, shared: &str, read: bool, pace: f64| {
            let Ok(realm) = ceh_core::model::DocumentId::new(realm) else { return false };
            if !current() || Instant::now() >= deadline {
                return false;
            }
            if read {
                self.think();
            }
            crate::trusted_input::person_click_while(connection, context, &realm, shared, pace, || current() && Instant::now() < deadline)
        };
        // A button the page does not offer within a few seconds is left to the person, who still has the time.
        let Some((_, next)) = wait_target(connection, "next", Some(document), Instant::now() + HAND_OVER_AFTER) else {
            progress(refused.get());
            return if current() { Unclicked("Siguiente") } else { Failed };
        };
        progress("filled_field_verified");
        if !click(connection, document, &next, true, pace) {
            return Failed;
        }
        progress("next_click_dispatched");
        let Some((_, reserve)) = wait_target(connection, "reserve", Some(document), Instant::now() + HAND_OVER_AFTER) else {
            progress(refused.get());
            return if current() { Unclicked("Sí") } else { Failed };
        };
        progress("reserve_dialog_verified");
        if !click(connection, document, &reserve, !hurried, pace) {
            return Failed;
        }
        progress("reservation_click_dispatched");
        // A wrong code: the site opens the CAPTCHA page again, a new document, with a notice over it. The notice is
        // answered ("OK", then "Sí" of the confirmation after it); the new slot list and image go to Telegram.
        let dialog = |connection: &mut BidiConnection| {
            let reply = connection.call_before("script.callFunction", json!({
                "target":{"context":context},"awaitPromise":false,
                "functionDeclaration":include_str!("observation/booking-dialog.js")
            }), (Instant::now() + Duration::from_secs(2)).min(deadline)).ok()?;
            let seen = reply["realm"].as_str().filter(|seen| *seen != document)?.to_owned();
            let step = returned_node(&reply).map(str::to_owned)
                .or_else(|| reply["result"]["value"].as_str().filter(|value| *value == "ready").map(str::to_owned))?;
            Some((seen, step))
        };
        // The review: every box is ticked, one click at a time, until the page reports them all ticked.
        let mut review = None;
        let (mut answered, mut ready) = (0, false);
        for _ in 0..4 {
            let (seen, found) = loop {
                if !current() {
                    return Failed;
                }
                if Instant::now() >= deadline {
                    progress(refused.get());
                    return Unclicked("review");
                }
                if let Some(found) = target(connection, "review", None) {
                    break found;
                }
                if let Some((seen, step)) = dialog(connection) {
                    // The notice may open a moment after the page: "ready" counts when read twice in a row.
                    if step == "ready" {
                        if std::mem::replace(&mut ready, true) {
                            progress("captcha_page_reloaded");
                            return Failed;
                        }
                        std::thread::sleep(Duration::from_millis(300));
                        continue;
                    }
                    ready = false;
                    if answered >= 3 || !click(connection, &seen, &step, true, 1.0) {
                        return Failed;
                    }
                    answered += 1;
                    progress("reload_notice_answered");
                }
                std::thread::sleep(Duration::from_millis(150));
            };
            if seen == document {
                return Failed;
            }
            if found == "checked" {
                review = Some(seen);
                break;
            }
            if !click(connection, &seen, &found, true, 1.0) {
                return Failed;
            }
        }
        let Some(review) = review else { return Failed };
        progress("review_slot_verified");
        let Some((_, confirm)) = wait_target(connection, "confirm", Some(&review), deadline) else {
            progress(refused.get());
            return if current() { Unclicked("Confirmar") } else { Failed };
        };
        if ceh_core::booking::FINAL_CLICK_WITHHELD {
            // A test build: everything is filled and ticked, the final click is left to the person.
            progress("final_click_withheld");
            return Applied;
        }
        if !click(connection, &review, &confirm, true, 1.0) {
            return Failed;
        }
        progress("final_click_dispatched");
        Applied
    }

    pub fn plan(
        &mut self,
        connection: &mut BidiConnection,
        now: u64,
    ) -> Result<NativeStep, BrowserError> {
        let planned_at = Instant::now();
        match self.flow.control().mode() {
            ControlMode::Paused => return Err(BrowserError::Paused),
            ControlMode::Manual => return Err(BrowserError::ManualOwnership),
            ControlMode::Automatic => {}
        }
        let page = self
            .observer
            .observe_with_actions(
                connection,
                &self.profile.fill_mode,
                self.last,
                self.pending.as_ref().map(|p| p.1),
            )
            .map_err(|_| BrowserError::NoObservation)?;
        if self
            .pending
            .as_ref()
            .is_some_and(|(doc, _)| doc != &page.observation.document)
        {
            self.pending = None;
        }
        // A start wait may end at its floor once the protection script has finished its checks (cookie names only).
        let ready=self.preparation.wants_signal(now)&&self.observer.network_quiet_for()>=READY_QUIET&&{let cookie=crate::evidence::read_cookie_names(connection).is_some_and(|names|crate::evidence::challenge_cookies_ready(&names));
            // The cookie calls took time: look at the network again once what arrived meanwhile is taken in.
            cookie&&self.observer.drain_events(connection).is_ok()&&self.observer.network_quiet_for()>=READY_QUIET};
        let preparation=self.preparation.observe_ready(&page.observation,page.page.snapshot.official,now,self.observer.network_quiet(),ready).map_err(|_|BrowserError::InvalidControl)?;
        if preparation!=PreparationDecision::Continue{
            let reload=preparation==PreparationDecision::ReloadGet;
            let effects=match preparation{PreparationDecision::WaitUntil(deadline)=>vec![FlowEffect::WaitUntil(deadline)],PreparationDecision::Hold=>vec![FlowEffect::Hold],_=>vec![FlowEffect::ReobserveAt(now)]};
            let report=serde_json::json!({"flow":self.flow.diagnostics(),"preparation":match preparation{PreparationDecision::WaitUntil(_)=>"wait",PreparationDecision::ReloadGet=>"reload_get",PreparationDecision::Hold=>"hold",PreparationDecision::Continue=>"continue"},"page":crate::report_state::page_state(&page.page.snapshot)});
            let update=DriverUpdate{preparing:true,observation:page.observation.clone(),effects,control:self.flow.control(),offices:vec![],details:Default::default(),calendar:false,receipts:vec![],applicant_prepared:false,report};
            return Ok(NativeStep{page,recovery:None,update,now,preparation_reload:reload,planned_at});
        }
        let mut facts = PageFacts {
            appointment_ready_at: self.appointment_ready_at,
            confirm_appointment_round: self.confirm_appointment_round,
            applicant_banner_reload_seconds: self.applicant_banner_reload_seconds,
            authentication: if self.profile.access_mode == "certificate" {
                AuthenticationMode::Certificate
            } else {
                AuthenticationMode::Clave
            },
            clave_method: if self.profile.clave_method == "permanente" {
                ClaveMethod::Permanente
            } else {
                ClaveMethod::Movil
            },
            ..Default::default()
        };
        facts.recovery.official_site = page.page.snapshot.official;
        facts.recovery.endpoint = match page.page.snapshot.endpoint.as_str() {
            "acEntrada" => ceh_core::recovery::RecoveryEndpoint::ApplicantEntry,
            "acCitar" => ceh_core::recovery::RecoveryEndpoint::Availability,
            "acInfo" => ceh_core::recovery::RecoveryEndpoint::AuthInfo,
            _ => Default::default(),
        };
        facts.recovery.last_action = self.last;
        facts.recovery.pending_action = self.pending.as_ref().map(|p| p.1);
        let recovery = if matches!(
            page.observation.kind,
            PageKind::Expired | PageKind::ServerError | PageKind::Blocked | PageKind::RateLimited
        ) {
            let read = crate::recovery_controls::read(
                connection,
                &page,
                self.last,
                self.pending.as_ref().map(|p| p.1),
                false,
            )?;
            facts.recovery = read.facts;
            Some(read)
        } else {
            None
        };
        let offices = if page.observation.kind == PageKind::Office {
            let read = crate::public_details::read_offices(connection, &page)?;
            facts.office_count = read.offices.len();
            facts.office_choice_ready = self.office_choice.as_ref().is_some_and(|choice| {
                choice.offer.applies(&self.flow.control(), &page.observation.document, &read.offices)
                    && read.selected.as_ref().is_none_or(|selected| selected == &choice.label)
            });
            if !facts.office_choice_ready {
                if let Some(OfficeChoice { offer, .. }) = self.office_choice.take()
                    && offer.document == page.observation.document
                {
                    self.stale_office_choice = Some(offer.document);
                }
            } else {
                self.stale_office_choice = None;
            }
            facts.office_choice_stale = self.stale_office_choice.as_ref() == Some(&page.observation.document);
            update_office_cache(
                &mut self.office,
                page.observation.kind,
                read.selected,
                &read.offices,
            );
            read.offices
        } else {
            Vec::new()
        };
        if page.observation.kind != PageKind::Office {
            if let Some(OfficeChoice { offer, .. }) = self.office_choice.take()
                && offer.document == page.observation.document
            {
                self.stale_office_choice = Some(offer.document);
            }
            update_office_cache(&mut self.office, page.observation.kind, None, &[]);
        }
        if matches!(page.observation.kind, PageKind::Auth | PageKind::AuthWait) {
            let read = crate::auth::read_auth_facts(connection, &page)?;
            facts.certificate_method_available = read.certificate;
            facts.clave_method_available = if facts.clave_method == ClaveMethod::Permanente {
                read.permanente
            } else {
                read.movil
            };
            facts.clave_requires_attention = read.requires_attention;
            facts.clave_input_started = read.input_started;
        }
        facts.cookie_accept_available = crate::cookies::control_available(connection, &page)?;
        if matches!(page.observation.kind, PageKind::PostContactNoSlots | PageKind::RequestNoSlots | PageKind::RequestNoSlotsRestart) {
            facts.recovery.own_control = crate::exit::control_available(
                connection,
                &page,
                &crate::exit::ExitAction::from_action(match page.observation.kind {
                    PageKind::RequestNoSlots => ActionKind::NoSlotsSalir,
                    PageKind::RequestNoSlotsRestart => ActionKind::NoSlotsRestart,
                    _ => ActionKind::PostContactRestart,
                })?,
            )?;
        }
        let mut effects = self.accept_observation(page.observation.clone(), facts, now)?;
        if self.fresh_pass_requested {
            self.fresh_pass_requested = false;
            if self.flow.control().mode() == ControlMode::Automatic
                && fresh_pass_applicable(page.page.snapshot.official, page.observation.kind)
            {
                effects = self.flow.fresh_pass(now).map_err(|_| BrowserError::InvalidControl)?;
            }
        }
        // After "Try now" may have replaced the plan: the report describes the plan that is executed.
        let report = crate::report_state::driver_state(self.flow.diagnostics(), &facts, &page.page.snapshot);
        let update = DriverUpdate {
            preparing:false,
            observation: page.observation.clone(),
            effects,
            control: self.flow.control(),
            offices,
            details: Default::default(),
            calendar: false,
            receipts: Vec::new(),
            applicant_prepared: false,
            report,
        };
        Ok(NativeStep {
            page,
            recovery,
            update,
            now,
            preparation_reload:false,
            planned_at,
        })
    }
    pub fn execute(
        &mut self,
        connection: &mut BidiConnection,
        step: NativeStep,
    ) -> Result<DriverUpdate, BrowserError> {
        connection.set_scroll_pause(self.timings.scroll_ms());
        let candidates: Vec<_> = step
            .update
            .effects
            .iter()
            .filter_map(|e| match e {
                FlowEffect::AcceptCookies { guard } => Some((guard.clone(), ActionKind::Cookie)),
                FlowEffect::SelectCertificate { guard }
                | FlowEffect::SelectClaveMethod { guard, .. } => {
                    Some((guard.clone(), ActionKind::Auth))
                }
                _ => None,
            })
            .collect();
        let preparations: Vec<_> = step
            .update
            .effects
            .iter()
            .filter_map(|e| match e {
                FlowEffect::Prepare { guard, action } => Some((guard.clone(), *action)),
                _ => None,
            })
            .collect();
        let activations: Vec<_> = step
            .update
            .effects
            .iter()
            .filter_map(|e| match e {
                FlowEffect::Activate { guard, action } => Some((guard.clone(), *action)),
                _ => None,
            })
            .collect();
        let (now, planned_at) = (step.now, step.planned_at);
        let result = self.execute_inner(connection, step);
        if matches!(result, Err(BrowserError::Paused)) {
            self.cancelled_preactions.extend(candidates);
        } else if matches!(result, Err(BrowserError::StaleDocument)) {
            // A stale click is refused before the pointer is pressed: the cookie banner may be tried again.
            for (guard, action) in &candidates {
                if *action == ActionKind::Cookie {
                    self.flow.cookie_click_not_sent(guard);
                }
            }
            // The same holds for a form's own button: the page text changed between the two reads, the pointer was
            // never pressed. Without a receipt the flow takes the click as sent and holds on the unchanged page; as
            // unsent it waits the unsent-click delay and tries again against a fresh read.
            let at = now.saturating_add(planned_at.elapsed().as_millis() as u64);
            let mut ignored = Vec::new();
            for (guard, action) in &activations {
                let _ = self.receipt(guard, *action, DispatchOutcome::NotDispatched, &mut ignored, at);
            }
        }
        if matches!(result, Err(BrowserError::StaleDocument | BrowserError::NoObservation)) {
            // Typing that was cut off because the page changed under it sent nothing to the site: it ends as a failed
            // preparation, which the flow tries again, instead of leaving the flow waiting for a preparation that
            // never completes. A preparation that had already completed is left as it is (the call is refused).
            let at = now.saturating_add(planned_at.elapsed().as_millis() as u64);
            for (guard, action) in &preparations {
                let _ = self.flow.complete_preparation_at(guard, *action, ceh_core::flow::PreparationOutcome::Failed, at);
            }
        }
        result
    }
    fn execute_inner(
        &mut self,
        connection: &mut BidiConnection,
        step: NativeStep,
    ) -> Result<DriverUpdate, BrowserError> {
        if self.flow.control() != step.update.control {
            return Err(BrowserError::StaleCommand);
        }
        let NativeStep {
            page,
            recovery,
            mut update,
            now,
            preparation_reload,
            planned_at,
        } = step;
        let executing_since = planned_at;
        if preparation_reload{
            let control=self.flow.control();
            let guard=DocumentGuard{session:control.session().clone(),epoch:control.epoch(),document:page.observation.document.clone(),expected_page:PageKind::Province};
            let outcome=crate::refresh::reload_entry(connection,&mut self.observer,&self.gate,&guard)?;
            self.preparation.reload_sent(outcome,now).map_err(|_|BrowserError::InvalidControl)?;
            update.receipts.push(ActionReceipt{document:guard.document,action:ActionKind::Recovery,outcome});
            return Ok(update);
        }
        let effects = &update.effects;
        // The lifecycle owner can preserve the process and publish handoff first.
        if effects.contains(&FlowEffect::Handoff) {
            update.details =
                crate::public_details::read_booking(connection, &page, self.office.as_deref())
                    .unwrap_or_default();
            update.calendar = crate::public_details::read_calendar_layout(connection, &page);
        }
        let mut receipts = Vec::new();
        for effect in effects {
            match effect {
                FlowEffect::Prepare { guard, action } => {
                    // Typing is paced like a person's, so its time is added to the navigation budget.
                    let typing = match action {
                        ActionKind::Applicant => crate::typed_field::typing_budget(
                            self.profile.document_number.chars().count() + self.profile.full_name.chars().count(),
                            2,
                        ),
                        ActionKind::Contact => crate::typed_field::typing_budget(
                            self.profile.phone.chars().count() + 2 * self.profile.email.chars().count(),
                            3,
                        ),
                        _ => Duration::ZERO,
                    };
                    let deadline =
                        Instant::now() + Duration::from_secs_f64(self.timings.navigation_seconds()) + typing;
                    let result = match action {
                        ActionKind::Province | ActionKind::Procedure | ActionKind::Office => {
                            let selection = self.selection(*action)?;
                            crate::selection::prepare_selection(
                                connection,
                                &mut self.observer,
                                &self.gate,
                                guard,
                                &selection,
                                deadline,
                            )
                        }
                        ActionKind::Applicant => crate::applicant::prepare_applicant(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                            &crate::applicant::ApplicantInput::from_profile(&self.profile)?,
                            Duration::from_secs_f64(self.typing_ms / 1000.0),
                            deadline,
                        ),
                        ActionKind::Contact => {
                            let delay=self.contact_typing_ms;
                        crate::contact::prepare_contact(
                                connection,
                                &mut self.observer,
                                &self.gate,
                                guard,
                                &crate::contact::ContactInput::from_profile(&self.profile)?,
                                Duration::from_secs_f64(delay / 1000.0),
                                deadline,
                            )
                        }
                        _ => Err(BrowserError::Unsupported),
                    }?;
                    update.applicant_prepared = *action == ActionKind::Applicant
                        && result == ceh_core::flow::PreparationOutcome::Completed;
                    self.flow
                        .complete_preparation_at(guard, *action, result, now.saturating_add(executing_since.elapsed().as_millis() as u64))
                        .map_err(|_| BrowserError::InvalidControl)?;
                }
                FlowEffect::Activate { guard, action } => {
                    let outcome = match action {
                        ActionKind::Province | ActionKind::Procedure | ActionKind::Office => {
                            let selection = self.selection(*action)?;
                            crate::selection::activate_selection(
                                connection,
                                &mut self.observer,
                                &self.gate,
                                guard,
                                &selection,
                            )
                        }
                        ActionKind::Applicant => crate::applicant::activate_applicant(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                            &crate::applicant::ApplicantInput::from_profile(&self.profile)?,
                        ),
                        ActionKind::Contact => crate::contact::activate_contact(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                            &crate::contact::ContactInput::from_profile(&self.profile)?,
                        ),
                        ActionKind::Enter => crate::enter::activate_enter(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                        ),
                        ActionKind::Request => crate::request::activate_request(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                        ),
                        ActionKind::NoSlotsRestart
                        | ActionKind::NoSlotsSalir
                        | ActionKind::PostContactRestart => crate::exit::activate_exit(
                            connection,
                            &mut self.observer,
                            &self.gate,
                            guard,
                            &crate::exit::ExitAction::from_action(*action)?,
                        ),
                        _ => Err(BrowserError::Unsupported),
                    }?;
                    self.receipt(guard, *action, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::AcceptCookies { guard } => {
                    let outcome =
                        crate::cookies::accept(connection, &mut self.observer, &self.gate, guard)?;
                    self.receipt(guard, ActionKind::Cookie, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::EnterAuthentication { guard, .. } => {
                    let outcome = crate::auth::enter_portal(
                        connection,
                        &mut self.observer,
                        &self.gate,
                        guard,
                    )?;
                    self.receipt(guard, ActionKind::Auth, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::SelectCertificate { guard }
                | FlowEffect::SelectClaveMethod { guard, .. } => {
                    let choice = match effect {
                        FlowEffect::SelectCertificate { .. } => {
                            crate::auth::AuthenticationChoice::Certificate
                        }
                        FlowEffect::SelectClaveMethod {
                            method: ClaveMethod::Permanente,
                            ..
                        } => crate::auth::AuthenticationChoice::Permanente,
                        _ => crate::auth::AuthenticationChoice::Movil,
                    };
                    let published = Instant::now();
                    let flow = &mut self.flow;
                    let outcome = crate::auth::select_method(
                        connection,
                        &mut self.observer,
                        &self.gate,
                        guard,
                        choice,
                        || {
                            let _ = flow.certificate_published(
                                guard,
                                now.saturating_add(published.elapsed().as_millis() as u64),
                            );
                        },
                    )?;
                    self.receipt(guard, ActionKind::Auth, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::Reload { guard } | FlowEffect::FetchApplicant { guard } => {
                    let requested =
                        crate::refresh::plan_refresh(&page.observation, &page.page.snapshot)?;
                    if requested == crate::refresh::RefreshAction::RepeatAvailabilityPost
                        && self.profile.no_slots_mode != "repeat"
                    {
                        return Err(BrowserError::Unsupported);
                    }
                    let outcome = crate::refresh::execute_refresh(
                        connection,
                        &mut self.observer,
                        &self.gate,
                        guard,
                        requested,
                    )?;
                    let action = if matches!(guard.expected_page, PageKind::Applicant | PageKind::ApplicantNoSlots) {
                        ActionKind::ApplicantReload
                    } else {
                        ActionKind::RequestReload
                    };
                    self.receipt(guard, action, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::Recover {
                    guard,
                    action: ceh_core::recovery::RecoveryAction::ActivateOwnControl,
                } => {
                    let outcome = crate::recovery_controls::activate_own_control(
                        connection,
                        &mut self.observer,
                        &self.gate,
                        guard,
                        recovery.as_ref().ok_or(BrowserError::NoObservation)?,
                    )?;
                    self.receipt(guard, ActionKind::Recovery, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::Recover { guard, action: ceh_core::recovery::RecoveryAction::GetEntry } if self.appointment_ready_at.is_some() => {
                    let outcome = crate::refresh::start_fresh_pass(connection, &mut self.observer, &self.gate, guard)?;
                    self.receipt(guard, ActionKind::Recovery, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                }
                FlowEffect::Recover {
                    guard,
                    action: action @ (ceh_core::recovery::RecoveryAction::Reload
                    | ceh_core::recovery::RecoveryAction::GetCurrent
                    | ceh_core::recovery::RecoveryAction::GetEntry),
                } => {
                    let outcome = crate::recovery_navigation::execute_navigation(
                        connection, &mut self.observer, &self.gate, guard, *action,
                    )?;
                    let before = (self.last, self.pending.clone());
                    self.receipt(guard, ActionKind::Recovery, outcome, &mut receipts, now.saturating_add(executing_since.elapsed().as_millis() as u64))?;
                    if outcome == DispatchOutcome::Dispatched {
                        (self.last, self.pending) = recovery_memory(*action, before.0, before.1);
                    }
                }
                // Recovery that replaces the browser is handled by the lifecycle owner.
                _ => {}
            }
        }
        update.receipts = receipts;
        update.control = self.flow.control();
        Ok(update)
    }
    /// Only called by the owning worker after successful copy preparation.
    /// The values are used for the private budget key and never exposed in the journal.
    pub fn copied_budget_identity(
        &mut self,
        connection: &mut BidiConnection,
        expected: &Observation,
    ) -> Result<(String, String), BrowserError> {
        if self.profile.fill_mode != "copy" {
            return Err(BrowserError::Unsupported);
        }
        let fresh = self.observer.observe(connection, "copy").map_err(|_| BrowserError::NoObservation)?;
        if !fresh.page.snapshot.official || fresh.observation.document != expected.document
            || !matches!(fresh.observation.kind, PageKind::Applicant | PageKind::ApplicantNoSlots)
        {
            return Err(BrowserError::StaleDocument);
        }
        let expression = r#"(() => {
          if (location.origin !== 'https://icp.administracionelectronica.gob.es') return null;
          const field = document.querySelector('input#txtIdCitado');
          const number = field?.value?.trim();
          if (!number || number.length > 128) return null;
          const radio = document.querySelector('input[name="rdbTipoDoc"]:checked');
          const kind = {rdbTipoDocNie:'NIE',rdbTipoDocDni:'DNI',rdbTipoDocPas:'PASSPORT'}[radio?.id]
            ?? (/^[XYZ]\d{7}[A-Z]$/i.test(number) ? 'NIE' : /^\d{8}[A-Z]$/i.test(number) ? 'DNI' : 'PASSPORT');
          return JSON.stringify([kind, number]);
        })()"#;
        let value = connection.call("script.evaluate", serde_json::json!({
            "target":{"realm":expected.document.as_str()},"expression":expression,"awaitPromise":false
        })).map_err(|_| BrowserError::NoObservation)?;
        let data = value["result"]["value"].as_str().filter(|v| v.len() <= 1024)
            .ok_or(BrowserError::NoObservation)?;
        serde_json::from_str(data).map_err(|_| BrowserError::NoObservation)
    }

    fn selection(&self, action: ActionKind) -> Result<crate::selection::Selection, BrowserError> {
        match action {
            ActionKind::Province => crate::selection::Selection::province(&self.profile.province),
            ActionKind::Procedure => {
                let office = if self.profile.procedure == "recoger" && !self.profile.office.trim().is_empty() {
                    Some(self.profile.office.as_str())
                } else {
                    None
                };
                crate::selection::Selection::procedure_with_office(&self.profile.procedure, office)
            }
            ActionKind::Office => Ok(match &self.office_choice {
                Some(choice) => crate::selection::Selection::chosen_office(&choice.label, &choice.offer.offices),
                None => crate::selection::Selection::single_office(),
            }),
            _ => Err(BrowserError::Unsupported),
        }
    }
    fn receipt(
        &mut self,
        guard: &DocumentGuard,
        action: ActionKind,
        outcome: DispatchOutcome,
        out: &mut Vec<ActionReceipt>,
        now: u64,
    ) -> Result<(), BrowserError> {
        self.flow
            .acknowledge_dispatch_at(guard, action, outcome, now)
            .map_err(|_| BrowserError::InvalidControl)?;
        if outcome != DispatchOutcome::NotDispatched {
            self.last = Some(action);
            self.pending = Some((guard.document.clone(), action));
        }
        out.push(ActionReceipt {
            document: guard.document.clone(),
            action,
            outcome,
        });
        Ok(())
    }
}

fn update_office_cache(
    cache: &mut Option<String>,
    kind: PageKind,
    selected: Option<String>,
    offices: &[String],
) {
    if kind == PageKind::Office {
        *cache = selected.or_else(|| {
            if offices.len() == 1 {
                offices.first().cloned()
            } else {
                None
            }
        });
    } else if matches!(
        kind,
        PageKind::Province
            | PageKind::Procedure
            | PageKind::Auth
            | PageKind::Applicant
            | PageKind::ApplicantNoSlots
            | PageKind::RequestMenu
            | PageKind::RequestNoSlots
            | PageKind::RequestNoSlotsRestart
            | PageKind::PostContactNoSlots
    ) {
        *cache = None;
    }
}
#[cfg(test)]
mod office_memory_tests {
    use super::*;
    #[test]
    fn current_office_never_inherits_a_previous_pass_or_unresolved_choice() {
        let mut cached = Some("OLD OFFICE".to_owned());
        update_office_cache(&mut cached, PageKind::Province, None, &[]);
        assert!(cached.is_none());
        update_office_cache(&mut cached, PageKind::Office, None, &["ONE".into()]);
        assert_eq!(cached.as_deref(), Some("ONE"));
        update_office_cache(&mut cached, PageKind::Contact, None, &[]);
        assert_eq!(cached.as_deref(), Some("ONE"));
        update_office_cache(
            &mut cached,
            PageKind::Office,
            None,
            &["ONE".into(), "TWO".into()],
        );
        assert!(cached.is_none());
        update_office_cache(
            &mut cached,
            PageKind::Office,
            Some("TWO".into()),
            &["ONE".into(), "TWO".into()],
        );
        assert_eq!(cached.as_deref(), Some("TWO"));
        update_office_cache(&mut cached, PageKind::Applicant, None, &[]);
        assert!(cached.is_none());
    }
}

#[cfg(test)]
mod fresh_pass_tests {
    use super::fresh_pass_applicable;
    use ceh_core::model::PageKind;

    #[test]
    fn fresh_pass_only_runs_on_official_pages_that_are_not_captcha_or_booking() {
        assert!(fresh_pass_applicable(true, PageKind::ApplicantNoSlots));
        assert!(fresh_pass_applicable(true, PageKind::RequestNoSlots));
        assert!(!fresh_pass_applicable(true, PageKind::Captcha), "a captcha belongs to the person");
        assert!(!fresh_pass_applicable(true, PageKind::Booking), "a booking screen belongs to the person");
        assert!(!fresh_pass_applicable(false, PageKind::AuthWait), "the Cl@ve provider page is not the site");
        assert!(!fresh_pass_applicable(false, PageKind::Applicant));
    }
}

#[cfg(test)]
mod submit_refusal_tests {
    #[test]
    fn every_refusal_of_the_submit_script_reaches_the_report() {
        let script = include_str!("observation/booking-submit.js");
        let refusals = regex::Regex::new(r#"(?:return|\|\||:)\s*"([a-z_]+)"#).unwrap();
        let mut named = 0;
        for cap in refusals.captures_iter(script) {
            let piece = &cap[1];
            if piece == "checked" {
                continue;
            }
            named += 1;
            assert!(super::submit_refusal(piece).is_some(), "{piece} is missing from submit_refusal");
        }
        assert!(named >= 15, "the script names its refusals: {named}");
        assert_eq!(super::submit_refusal("checked"), None);
    }

    #[test]
    fn the_submit_script_takes_the_page_under_any_province_folder_of_the_site() {
        let script = include_str!("observation/booking-submit.js");
        let literal = script.lines().find_map(|line| line.trim().strip_prefix("const SITE_PATH = /")?.strip_suffix("/;")).unwrap();
        let site_path = regex::Regex::new(&literal.replace("\\/", "/")).unwrap();
        let page = |path: &str| site_path.captures(path).map(|found| found[1].to_owned());
        for folder in ["icpplus", "icpplustieb", "icpplustiem", "icpco", "icpplustie"] {
            assert_eq!(page(&format!("/{folder}/acVerificarCita")).as_deref(), Some("acVerificarCita"), "{folder}");
        }
        assert_eq!(page("/icpplustiem/acVerificarCita;jsessionid=ABC").as_deref(), Some("acVerificarCita"));
        assert_eq!(page("/icpplustiem//acGrabarCita/").as_deref(), Some("acGrabarCita"));
        assert_eq!(page("/acVerificarCita"), None, "a page name needs its folder");
        assert_eq!(page("/one/two/acVerificarCita"), None, "only one folder");
    }
}
