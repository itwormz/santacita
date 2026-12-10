//! Notification data and transport. Never drives or inspects the browser.
use ceh_core::{time as ctime, wire::parse_date};
use regex::Regex;
use reqwest::{
    Url,
    header::{HeaderName, HeaderValue},
};
use serde_json::{Value, json};
use std::{
    io::Read,
    sync::LazyLock,
    time::{Duration, Instant, SystemTime},
};
use zeroize::Zeroize;
const EVENTS: &[&str] = &["auth", "office", "booking", "error"];
/// "The bot waits on a page it does not know": the message goes out after this long, once for the page. It is not
/// one of the default events: a profile has to choose it.
pub const STUCK_AFTER_SECONDS: u64 = 60;
const VARIABLES: &[&str] = &[
    "message",
    "event",
    "profile",
    "province",
    "timestamp",
    "event_id",
];
const RESPONSE_LIMIT: u64 = 256 * 1024;
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*(\w+)\s*\}\}").unwrap());
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationError {
    InvalidConfig,
    InvalidResponse,
    Stale,
    Network,
    TooLarge,
    Http(u16),
    ExistingWebhook,
    Busy,
    SecretStorage,
    Expired,
}
impl std::fmt::Display for NotificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "notification: {self:?}")
    }
}
impl std::error::Error for NotificationError {}
fn yes(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
pub fn defaults() -> Value {
    json!({"telegram":{"enabled":false,"events":EVENTS,"recipients":[],"secret_ref":""},"webhook":{"enabled":false,"events":EVENTS,"secret_ref":""}})
}
pub fn settings(raw: &Value) -> Value {
    let mut value = defaults();
    for channel in ["telegram", "webhook"] {
        if let Some(source) = raw[channel].as_object() {
            value[channel]
                .as_object_mut()
                .unwrap()
                .extend(source.clone());
        }
    }
    value
}
/// What the live search knows about the current page, as the notification planner needs it.
#[derive(Clone, Debug)]
pub struct NotificationStateInput {
    pub run_id: String,
    pub document: Option<String>,
    pub page: ceh_core::model::PageKind,
    /// The person must act (office choice, authentication, captcha, date selection).
    pub attention: bool,
    pub booking_handoff: bool,
    pub paused: bool,
    pub connection_lost: bool,
    pub failed: bool,
    pub finished: bool,
    pub offices: Vec<String>,
    pub booking_details: Option<Value>,
    /// The booking page is a calendar (`DriverUpdate::calendar`).
    pub booking_calendar: bool,
    pub booking_details_pending: bool,
    pub browser: Option<String>,
    /// What the person needs to know about a sign-in or a stopped search (the service, how they sign in, why and
    /// where the search stopped, when, how many checks it made). Only fixed names and numbers: never page text.
    pub service: Option<String>,
    pub access: Option<String>,
    pub reason: Option<String>,
    pub stop_page: Option<ceh_core::model::PageKind>,
    pub at: Option<String>,
    pub checks: Option<u64>,
    /// How long the search has waited on this page for a person, and why (a fixed name of the flow).
    pub stuck_seconds: Option<u64>,
    pub hold_reason: Option<String>,
}
impl Default for NotificationStateInput {
    fn default() -> Self {
        Self {
            run_id: String::new(),
            document: None,
            page: ceh_core::model::PageKind::Unknown,
            attention: false,
            booking_handoff: false,
            paused: false,
            connection_lost: false,
            failed: false,
            finished: false,
            offices: Vec::new(),
            booking_details: None,
            booking_calendar: false,
            booking_details_pending: false,
            browser: None,
            service: None,
            access: None,
            reason: None,
            stop_page: None,
            at: None,
            checks: None,
            stuck_seconds: None,
            hold_reason: None,
        }
    }
}
/// The state dictionary Python's runner publishes (`screen`, `stage`, `mode`, ...), built from typed facts.
pub fn notification_state(input: &NotificationStateInput) -> Value {
    use ceh_core::model::PageKind;
    let screen = if input.attention {
        match input.page {
            PageKind::Office => "Выбор офиса",
            PageKind::Booking => "Выбор ситы",
            PageKind::Captcha => "Капча",
            PageKind::Auth | PageKind::AuthWait => "Авторизация",
            _ => "",
        }
    } else if input.page == PageKind::Office {
        TRANSIENT_SCREEN
    } else {
        ""
    };
    let office = input.page == PageKind::Office;
    let mut state = json!({
        "run_id": input.run_id,
        "document": input.document,
        "mode": if input.attention || input.booking_handoff { "manual" } else { "working" },
        "screen": screen,
        "stage": if office { "office" } else { "" },
        "paused": input.paused,
        "connection_lost": input.connection_lost,
        "booking_handoff": input.booking_handoff,
        "failed": input.failed,
        "finished": input.finished,
        "available_offices": if office { json!(input.offices) } else { json!([]) },
        "booking_details_pending": input.booking_details_pending,
    });
    if let Some(details) = &input.booking_details {
        state["booking_details"] = details.clone();
    }
    if input.booking_calendar {
        state["booking_calendar"] = json!(true);
    }
    if let Some(browser) = &input.browser {
        state["browser"] = json!(browser);
    }
    for (key, value) in [("service", &input.service), ("access", &input.access), ("reason", &input.reason), ("at", &input.at)] {
        if let Some(value) = value {
            state[key] = json!(value);
        }
    }
    if let Some(page) = input.stop_page.and_then(|page| serde_json::to_value(page).ok()) {
        state["stop_page"] = page;
    }
    if let Some(checks) = input.checks {
        state["checks"] = json!(checks);
    }
    if let Some(seconds) = input.stuck_seconds {
        state["stuck_seconds"] = json!(seconds);
    }
    if let Some(reason) = &input.hold_reason {
        state["hold_reason"] = json!(reason);
    }
    state
}
/// A Telegram connection link stays valid this long (Python 0.3.3+).
pub const PAIRING_LIFETIME_SECONDS: u64 = 300;
const TRANSIENT_SCREEN: &str = "Проверяем страницу";
pub fn state_event(state: &Value) -> Option<&'static str> {
    state_event_with(state, false)
}
/// Python 0.3.6 `state_event`: with `include_transient` the brief "inspecting the same office page"
/// state of a working/waiting search still counts as the office screen.
pub fn state_event_with(state: &Value, include_transient: bool) -> Option<&'static str> {
    if yes(state, "failed") {
        return Some("error");
    }
    if yes(state, "finished")
        || state["mode"] == "finished"
        || yes(state, "connection_lost")
        || yes(state, "paused")
    {
        return None;
    }
    if yes(state, "booking_handoff") {
        return Some("booking");
    }
    if include_transient
        && state["screen"] == TRANSIENT_SCREEN
        && state["stage"] == "office"
        && state["document"].as_str().is_some_and(|document| !document.is_empty())
        && matches!(state["mode"].as_str(), Some("manual" | "working" | "waiting"))
    {
        return Some("office");
    }
    if state["mode"] != "manual" && !(include_transient && state["mode"] == "working") {
        return None;
    }
    match state["screen"].as_str() {
        Some("Выбор офиса") => Some("office"),
        Some("Выбор ситы" | "Капча") => Some("booking"),
        Some("Авторизация сертификатом" | "Cl@ve Móvil" | "Cl@ve Permanente" | "Авторизация") => {
            Some("auth")
        }
        // A page that has no screen of its own (the bot does not know it) and has been waited on for long enough.
        Some("") if state["stuck_seconds"].as_u64().is_some_and(|seconds| seconds >= STUCK_AFTER_SECONDS) => Some("stuck"),
        _ => None,
    }
}
type RouterKey = (Value, Value, &'static str);
#[derive(Default)]
pub struct EventRouter {
    last: Option<RouterKey>,
}
impl EventRouter {
    pub fn observe(&mut self, state: &Value) -> Option<&'static str> {
        if !yes(state, "failed") && (yes(state, "connection_lost") || yes(state, "paused")) {
            return None;
        }
        let event = state_event(state);
        let active = state_event_with(state, true);
        let document = if matches!(active, Some("office" | "stuck")) { state["document"].clone() } else { Value::Null };
        let identity = (state["run_id"].clone(), document);
        // The runner briefly publishes working mode while inspecting the same attention screen;
        // an alert that was already queued must not be re-armed.
        if event.is_none()
            && let (Some((run, doc, last_kind)), Some(active)) = (&self.last, active)
            && *run == identity.0
            && *doc == identity.1
            && *last_kind == active
        {
            return None;
        }
        let key = event.map(|kind| (identity.0, identity.1, kind));
        let previous = std::mem::replace(&mut self.last, key.clone());
        if key.is_some() && key != previous { event } else { None }
    }
}
#[derive(Clone)]
pub struct Cancellation(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Cancellation {
    fn new() -> Self {
        Self(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            true,
        )))
    }
    pub fn current(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn cancel(&self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
pub type BookingHandler = std::sync::Arc<dyn Fn(BookingRequest) -> bool + Send + Sync>;

pub enum BookingAction {
    Select(ceh_core::booking::Offer),
    ReadCaptcha { target: ceh_core::booking::BookingTarget, response: std::sync::mpsc::SyncSender<Option<String>> },
    ReadConfirmation(std::sync::mpsc::SyncSender<Option<String>>),
    ReadRecovery(std::sync::mpsc::SyncSender<Option<ceh_core::booking::BookingRecovery>>),
    Restart,
    /// `handoff` names the button the app could not press after typing the code, left to the person. For a day of
    /// a calendar page, `chosen` gets the time the app picked with the number of free ones, or the day that was
    /// pressed when it has none left (empty: no day of the table has any; the code stays typed).
    FillCaptcha {
        target: ceh_core::booking::BookingTarget, image: String, code: zeroize::Zeroizing<String>,
        handoff: std::sync::mpsc::SyncSender<&'static str>,
        chosen: std::sync::mpsc::SyncSender<Result<(ceh_core::booking::Offer, usize), String>>,
    },
    Decline,
}

pub struct BookingRequest {
    pub action: BookingAction,
    pub document: String,
    pub expires: std::time::Instant,
    pub result: std::sync::mpsc::SyncSender<bool>,
}

pub struct DeliveryIntent {
    channel: &'static str,
    config: Value,
    event: Value,
    message: String,
    cancellation: Cancellation,
    calendar: Option<Value>,
    /// The booking page is a calendar: the CAPTCHA goes out at once and a day is booked (`day_prompt`).
    calendar_days: bool,
    booking_document: Option<String>,
    language: String,
}
impl DeliveryIntent {
    pub fn channel(&self) -> &'static str {
        self.channel
    }
    pub fn config(&self) -> &Value {
        &self.config
    }
    pub fn event(&self) -> &Value {
        &self.event
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancellation.clone()
    }
}
pub struct NotificationPlanner {
    router: EventRouter,
    telegram_router: EventRouter,
    profile: Option<String>,
    visit: Option<Value>,
    cancellation: Cancellation,
    closed: bool,
}
impl Default for NotificationPlanner {
    fn default() -> Self {
        Self {
            router: EventRouter::default(),
            telegram_router: EventRouter::default(),
            profile: None,
            visit: None,
            cancellation: Cancellation::new(),
            closed: false,
        }
    }
}
impl NotificationPlanner {
    fn invalidate(&mut self) {
        self.cancellation.cancel();
        self.cancellation = Cancellation::new();
    }
    pub fn reset(&mut self) {
        self.invalidate();
        self.router = EventRouter::default();
        self.telegram_router = EventRouter::default();
        self.visit = None;
    }
    pub fn stop(&mut self) {
        self.reset();
        self.closed = true;
        self.cancellation.cancel();
    }
    pub fn observe(
        &mut self,
        profile: &str,
        label: &str,
        province: &str,
        state: &Value,
        language: &str,
        raw_config: &Value,
    ) -> Result<Vec<DeliveryIntent>, NotificationError> {
        if self.closed || profile.is_empty() {
            return Ok(Vec::new());
        }
        if self.profile.as_deref() != Some(profile) {
            self.reset();
            self.profile = Some(profile.into());
        }
        let event = self.router.observe(state);
        let kind = state_event(state);
        // A different attention visit (another office page, another run) cancels pending deliveries.
        let mut active = state_event_with(state, true);
        if active.is_none() && (yes(state, "paused") || yes(state, "connection_lost")) {
            // Keep the retained office visit through an interruption.
            let mut resumed = state.clone();
            resumed["paused"] = json!(false);
            resumed["connection_lost"] = json!(false);
            if state_event_with(&resumed, true) == Some("office") {
                active = Some("office");
            }
        }
        let document = if matches!(active, Some("office" | "stuck")) { state["document"].clone() } else { Value::Null };
        let visit = json!([profile, state["run_id"], document, active]);
        if self.visit.as_ref() != Some(&visit) {
            self.invalidate();
            self.visit = Some(visit);
        }
        let telegram_event = if kind == Some("booking") && yes(state, "booking_details_pending") {
            None
        } else {
            self.telegram_router.observe(state)
        };
        let Some(kind) = event.or(telegram_event) else {
            return Ok(Vec::new());
        };
        let browser = browser_label(&state["browser"]);
        let mut payload = match browser {
            Some(browser) => make_event_with_browser(kind, label, province, language, browser)?,
            None => make_event(kind, label, province, language)?,
        };
        add_situation_fields(kind, state, &mut payload);
        let config = settings(raw_config);
        let mut result = Vec::new();
        for (channel, event) in [("telegram", telegram_event), ("webhook", event)] {
            let Some(event) = event else {
                continue;
            };
            let config = &config[channel];
            // The help message has no switch of its own: it goes where a stopped search goes.
            let wanted = if event == "stuck" { "error" } else { event };
            if !yes(config, "enabled")
                || !config["events"]
                    .as_array()
                    .is_some_and(|events| events.contains(&json!(wanted)))
            {
                continue;
            }
            let message = if channel == "telegram" {
                let message = situation_message(kind, &payload, language, state)
                    .unwrap_or_else(|| telegram_message(&payload, language, &state["booking_details"], &state["available_offices"]));
                match browser {
                    Some(browser) => with_browser_name(&message, browser),
                    None => message,
                }
            } else {
                text(&payload, "message", "").into()
            };
            result.push(DeliveryIntent {
                channel,
                config: config.clone(),
                event: payload.clone(),
                message,
                cancellation: self.cancellation.clone(),
                calendar: (channel == "telegram" && event == "booking")
                    .then(|| state["booking_details"].clone()),
                calendar_days: state["booking_calendar"] == true,
                booking_document: state["document"].as_str().map(str::to_owned),
                language: language.to_owned(),
            });
        }
        Ok(result)
    }
}
impl Drop for NotificationPlanner {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}
pub struct NotificationRequest {
    url: String,
    method: &'static str,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}
impl NotificationRequest {
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn body(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }
    pub fn method(&self) -> &str {
        self.method
    }
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }
}
impl Drop for NotificationRequest {
    fn drop(&mut self) {
        self.url.zeroize();
        for (_, value) in &mut self.headers {
            value.zeroize();
        }
        if let Some(body) = &mut self.body {
            body.zeroize();
        }
    }
}
impl std::fmt::Debug for NotificationRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NotificationRequest([REDACTED])")
    }
}
fn text<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v[key].as_str().unwrap_or(default)
}
pub fn expand(value: &str, event: &Value) -> Result<String, NotificationError> {
    let mut invalid = false;
    let result = VARIABLE
        .replace_all(value, |capture: &regex::Captures<'_>| {
            let key = &capture[1];
            if !VARIABLES.contains(&key) || event.get(key).is_none() {
                invalid = true;
                return String::new();
            }
            match &event[key] {
                Value::String(value) => value.clone(),
                value => value.to_string(),
            }
        })
        .into_owned();
    if invalid {
        Err(NotificationError::InvalidConfig)
    } else {
        Ok(result)
    }
}
fn walk(value: &mut Value, event: &Value) -> Result<(), NotificationError> {
    match value {
        Value::String(value) => *value = expand(value, event)?,
        Value::Array(values) => {
            for value in values {
                walk(value, event)?;
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                walk(value, event)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub fn webhook_request(
    config: &Value,
    event: &Value,
) -> Result<NotificationRequest, NotificationError> {
    let raw = config["url"]
        .as_str()
        .ok_or(NotificationError::InvalidConfig)?;
    if raw.chars().any(char::is_whitespace) {
        return Err(NotificationError::InvalidConfig);
    }
    let mut url = Url::parse(raw).map_err(|_| NotificationError::InvalidConfig)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(NotificationError::InvalidConfig);
    }
    let method = match text(config, "method", "POST") {
        "POST" => "POST",
        "GET" => "GET",
        _ => return Err(NotificationError::InvalidConfig),
    };
    let mut headers = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for row in config["headers"].as_array().into_iter().flatten() {
        let name = text(row, "name", "");
        let value = text(row, "value", "");
        let lower = name.to_ascii_lowercase();
        if HeaderName::from_bytes(name.as_bytes()).is_err()
            || ["host", "content-length", "transfer-encoding", "connection"]
                .contains(&lower.as_str())
            || !names.insert(lower)
            || value
                .chars()
                .any(|c| ['\r', '\n', '\0'].contains(&c) || u32::from(c) > 255)
        {
            return Err(NotificationError::InvalidConfig);
        }
        headers.push((name.to_owned(), value.to_owned()));
    }
    let body_mode = text(config, "body_mode", "standard");
    if !["standard", "custom"].contains(&body_mode) {
        return Err(NotificationError::InvalidConfig);
    }
    if let Some(query) = config["query"].as_array() {
        for row in query {
            let name = text(row, "name", "");
            if name.trim().is_empty() {
                return Err(NotificationError::InvalidConfig);
            }
            let value = expand(text(row, "value", ""), event)?;
            url.query_pairs_mut().append_pair(name, &value);
        }
    }
    let body = if method == "POST" {
        let value = if body_mode == "custom" {
            let mut value = serde_json::from_str(text(config, "body", ""))
                .map_err(|_| NotificationError::InvalidConfig)?;
            walk(&mut value, event)?;
            value
        } else {
            event.clone()
        };
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        Some(serde_json::to_vec(&value).map_err(|_| NotificationError::InvalidConfig)?)
    } else {
        None
    };
    Ok(NotificationRequest {
        url: url.to_string(),
        method,
        headers,
        body,
    })
}
pub fn recipient_from_chat(chat: &Value) -> Option<Value> {
    let id = match &chat["id"] {
        Value::String(id) => id.clone(),
        Value::Number(id) => id.to_string(),
        _ => return None,
    };
    let label = chat["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let words = [chat["first_name"].as_str(), chat["last_name"].as_str()]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if words.is_empty() { id.clone() } else { words }
        });
    Some(
        json!({"id":id,"label":label,"type":text(chat,"type","private"),"username":text(chat,"username","")}),
    )
}
pub struct Pairing {
    username: String,
    code: String,
    created: u64,
    offset: Option<i64>,
    updates: Option<telegram_updates::Subscription>,
}
impl Pairing {
    pub fn new(username: &str, now: u64) -> Result<Self, NotificationError> {
        Self::generate(username, now)
    }
    fn generate(username: &str, now: u64) -> Result<Self, NotificationError> {
        Self::with_code(
            username,
            &format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            ),
            now,
        )
    }
    pub fn with_code(username: &str, code: &str, now: u64) -> Result<Self, NotificationError> {
        if username.len() < 5
            || !username
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || code.is_empty()
            || code.len() > 64
            || !code
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        {
            return Err(NotificationError::InvalidConfig);
        }
        Ok(Self {
            username: username.into(),
            code: code.into(),
            created: now,
            offset: None,
            updates: None,
        })
    }
    pub fn begin(
        telegram: &Telegram,
        delivery: &HttpDelivery,
        now: u64,
    ) -> Result<Self, NotificationError> {
        let info = telegram.call(delivery, "getWebhookInfo", json!({}), || true)?;
        if !text(&info, "url", "").is_empty() {
            return Err(NotificationError::ExistingWebhook);
        }
        let mut pairing = Self::generate(text(&telegram.check(delivery)?, "username", ""), now)?;
        pairing.subscribe(telegram)?;
        Ok(pairing)
    }

    pub fn poll(
        &mut self,
        telegram: &Telegram,
        delivery: &HttpDelivery,
        group: bool,
        now: impl Fn() -> u64,
    ) -> Result<Option<Value>, NotificationError> {
        if self.expired(now()) {
            return Err(NotificationError::Expired);
        }
        self.subscribe(telegram)?;
        let updates = self.updates.as_ref().expect("subscribed pairing")
            .updates(telegram, delivery, || !self.expired(now()))?;
        Ok(self.match_updates(&Value::Array(updates), group, now()))
    }

    fn subscribe(&mut self, telegram: &Telegram) -> Result<(), NotificationError> {
        if self.updates.is_none() {
            let plain = format!("/start {}", self.code);
            let addressed = format!("/start@{} {}", self.username, self.code);
            self.updates = Some(telegram_updates::Subscription::new(telegram, move |update| {
                let message = text(&update["message"], "text", "");
                message == plain || message == addressed
            })?);
        }
        Ok(())
    }
    pub fn link(&self, group: bool) -> String {
        format!(
            "https://t.me/{}?{}={}",
            self.username,
            if group { "startgroup" } else { "start" },
            self.code
        )
    }
    pub fn offset(&self) -> Option<i64> {
        self.offset
    }
    pub fn expired(&self, now: u64) -> bool {
        now.saturating_sub(self.created) >= PAIRING_LIFETIME_SECONDS * 1000
    }
    pub fn match_updates(&mut self, updates: &Value, group: bool, now: u64) -> Option<Value> {
        if self.expired(now) {
            return None;
        }
        for update in updates.as_array()? {
            let next = update["update_id"].as_i64().unwrap_or(0).checked_add(1)?;
            self.offset = Some(self.offset.unwrap_or(0).max(next));
            let message = &update["message"];
            let message_text = text(message, "text", "");
            let chat = &message["chat"];
            let kind = text(chat, "type", "");
            if [
                format!("/start {}", self.code),
                format!("/start@{} {}", self.username, self.code),
            ]
            .contains(&message_text.to_owned())
                && if group {
                    ["group", "supergroup"].contains(&kind)
                } else {
                    kind == "private"
                }
            {
                return recipient_from_chat(chat);
            }
        }
        None
    }
}

pub(crate) use ceh_core::i18n::tr;
pub fn make_event(
    kind: &str,
    profile: &str,
    province: &str,
    language: &str,
) -> Result<Value, NotificationError> {
    let now = ctime::Timestamp::now();
    make_event_with_metadata(
        kind,
        profile,
        province,
        language,
        &uuid::Uuid::new_v4().to_string(),
        &ceh_core::wire::rfc3339_auto(&now),
    )
}
pub fn make_event_with_metadata(
    kind: &str,
    profile: &str,
    province: &str,
    language: &str,
    event_id: &str,
    timestamp: &str,
) -> Result<Value, NotificationError> {
    let (title, action) = match kind {
        "auth" => (
            "Проверить авторизацию в Camoufox",
            "Проверить браузер и завершить вход при необходимости.",
        ),
        "office" => ("Требуется выбрать офис", "Выбрать офис в Camoufox."),
        "booking" => (
            "Открыт выбор ситы",
            "Выбрать дату и время, заполнить CAPTCHA и подтвердить запись в Camoufox.",
        ),
        "error" => (
            "Поиск завершился с ошибкой",
            "Открыть приложение и проверить диагностику.",
        ),
        "stuck" => (
            "Бот остановился и ждёт вас",
            "Открыть окно Camoufox и выполнить шаг на странице вручную. Когда страница станет боту знакомой, он продолжит сам.",
        ),
        "test" => ("Тестовое уведомление", "Подключение уведомлений проверено."),
        _ => return Err(NotificationError::InvalidConfig),
    };
    Ok(
        json!({"schema_version":1,"event_id":event_id,"event":kind,"timestamp":timestamp,"profile":profile,"province":province,"action_required":kind!="test","message":format!("{}\n\n{}: {profile}\n{}: {province}\n\n{}\n\nSantaCita",tr(title,language),tr("Профиль",language),tr("Провинция",language),tr(action,language))}),
    )
}
/// The browser name shown in user-facing texts; anything unusual is ignored (the text keeps "Camoufox").
fn browser_label(raw: &Value) -> Option<&str> {
    raw.as_str().filter(|name| {
        !name.is_empty() && name.chars().count() <= 40 && !name.chars().any(char::is_control)
    })
}
/// Replace the shipped "Camoufox" wording with the selected browser, after translation.
pub fn with_browser_name(text: &str, browser: &str) -> String {
    text.replace("Camoufox", browser)
}
pub fn make_event_with_browser(
    kind: &str,
    profile: &str,
    province: &str,
    language: &str,
    browser: &str,
) -> Result<Value, NotificationError> {
    let mut event = make_event(kind, profile, province, language)?;
    let message = with_browser_name(text(&event, "message", ""), browser);
    event["message"] = json!(message);
    Ok(event)
}
const MAX_OFFICE_ROWS: usize = 10;
fn office_names(offices: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in offices.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
/// Telegram text only; the webhook payload keeps the plain event message.
/// `offices` is the list of offered office names (or null) for `office` events.
pub fn telegram_message(event: &Value, language: &str, details: &Value, offices: &Value) -> String {
    if event["event"] == "office" && offices.is_array() {
        let names = office_names(offices);
        if names.is_empty() {
            return text(event, "message", "").into();
        }
        let mut rows: Vec<String> = names.iter().take(MAX_OFFICE_ROWS).map(|name| format!("• {name}")).collect();
        if names.len() > MAX_OFFICE_ROWS {
            rows.push(tr("Ещё офисов: {count}", language).replace("{count}", &(names.len() - MAX_OFFICE_ROWS).to_string()));
        }
        return format!(
            "🏢 {}\n\n{}: {}\n{}: {}\n\n{}:\n{}\n\n{}\n\nSantaCita",
            tr("Требуется выбрать офис", language),
            tr("Профиль", language),
            text(event, "profile", ""),
            tr("Провинция", language),
            text(event, "province", ""),
            tr("Доступные офисы", language),
            rows.join("\n"),
            tr("Ожидается выбор офиса.", language)
        );
    }
    if event["event"] != "booking" || !details.is_object() {
        return text(event, "message", "").into();
    }
    let mut rows = Vec::new();
    if let Some(office) =
        ceh_core::booking::normalize_booking_details(&json!({"office":details["office"]})).office
    {
        rows.push(format!("📍 {office}"));
    }
    let days = calendar_choice::calendar_days(details);
    let offers = details["offers"].as_array().map(Vec::as_slice).unwrap_or_default();
    if offers.len() > 8 || days.iter().any(|(_, times)| times.len() > 3) {
        for (day, mut times) in days {
            let Some(day) = parse_date(&day) else { continue };
            if times.len() > 3 {
                times = vec![times[0].clone(), times[(times.len() - 1) / 2].clone(), times[times.len() - 1].clone()];
            }
            rows.push(format!("• {:02}.{:02}.{:04} — {}", day.day(), day.month(), day.year(), times.join(" · ")));
        }
    } else {
        for offer in offers {
            let normalized = ceh_core::booking::normalize_booking_details(&json!({"offers":[offer]}));
            if let Some(offer) = normalized.offers.first()
                && let Some(day) = parse_date(&offer.date)
            {
                rows.push(format!("• {:02}.{:02}.{:04} — {}", day.day(), day.month(), day.year(), offer.time));
            }
        }
    }
    if rows.is_empty() {
        return text(event, "message", "").into();
    }
    format!(
        "🗓 {}\n\n{}: {}\n{}: {}\n\n{}\n\n{}\n\nSantaCita",
        tr("Открыт выбор ситы", language),
        tr("Профиль", language),
        text(event, "profile", ""),
        tr("Провинция", language),
        text(event, "province", ""),
        rows.join("\n"),
        tr("Запись оформляется вручную.", language)
    )
}
/// A short name from the app (a reason code, a page name): lower-case letters, digits and underscores only.
fn fixed_name(value: &Value) -> Option<&str> {
    value.as_str().filter(|name| !name.is_empty() && name.len() <= 48 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
}
/// The service as the person knows it ("Toma de huellas / TIE"): short, one line.
fn service_name(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|name| !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control))
}
fn page_title(name: &str) -> Option<&'static str> {
    Some(match name {
        "province" => "Выбор провинции",
        "procedure" => "Выбор услуги",
        "auth" => "Вход с Cl@ve",
        "auth_wait" => "Авторизация",
        "service_info" => "Сведения об услуге",
        "applicant" => "Форма заявителя",
        "applicant_no_slots" => "Форма заявителя · сит нет",
        "request_menu" => "Меню запроса",
        "request_no_slots" => "Сит нет",
        "request_no_slots_restart" => "Сит нет · новый проход",
        "post_contact_no_slots" => "Сит нет после выбора офиса",
        "office" => "Выбор офиса",
        "contact" => "Контактные данные",
        "booking" => "Выбор даты и времени",
        "expired" => "Сессия истекла",
        "server_error" => "Ошибка сервера",
        "blocked" => "Доступ временно ограничен",
        "rate_limited" => "HTTP 429",
        "captcha" => "CAPTCHA",
        "loading" => "Загрузка",
        "unreachable" => "Сайт недоступен",
        "unknown" => "Неизвестная страница",
        _ => return None,
    })
}
/// Why a search stopped, in words (the app's own stop codes); `Camoufox` stands for the browser's name.
fn reason_phrase(code: &str) -> Option<&'static str> {
    Some(match code {
        "search_browser_lost" => "браузер или вкладка недоступны",
        "browser_action_failed" => "действие не подтверждено, окно Camoufox оставлено открытым",
        "browser_observation_failed" => "не удалось прочитать страницу, окно Camoufox оставлено открытым",
        "browser_connection_lost" => "связь с Camoufox потеряна, открытое окно сохранено",
        "browser_recovery_required" => "требуется восстановление браузера, открытое окно сохранено",
        "browser_navigation_failed" => "не удалось открыть сайт",
        "site_certificate_untrusted" => "браузер не смог проверить сертификат сайта",
        "browser_in_background" => "клик не прошёл: окно Camoufox скрыто за другими окнами",
        "browser_start_failed" => "не удалось запустить Camoufox",
        "browser_not_installed" | "firefox_not_installed" => "выбранный браузер не найден",
        "browser_profile_unavailable" => "не удалось создать отдельный профиль браузера",
        "browser_profile_busy" => "браузер прежнего поиска ещё открыт",
        "browser_certificate_cache_failed" => "не удалось подготовить цепочку сертификатов сайта",
        "browser_auth_entry_changed" => "страница входа изменилась до клика",
        "browser_auth_entry_unconfirmed" | "browser_auth_entry_unavailable" => "не удалось нажать «Войти с Cl@ve»",
        "browser_unsupported" => "этот браузер пока не поддерживается",
        "repeat_request_unsafe" => "повторить запрос на этой странице небезопасно",
        "office_not_found" => "офис из профиля не найден на странице",
        "service_not_offered" => "в выбранном офисе нет услуги Recoger TIE",
        "statistics_unavailable" | "search_control_failed" | "appointment_budget_unavailable" | "budget_in_use" | "profile_invalid" | "profile_not_found"
        | "notification_secrets_unavailable" | "notification_transport_unavailable" => "внутренняя ошибка приложения",
        _ => return None,
    })
}
/// The facts of a sign-in or a stop as extra fields of the event (for a webhook); the plain message is unchanged.
/// Only fixed names and numbers are taken over, and only for these two events.
fn add_situation_fields(kind: &str, state: &Value, event: &mut Value) {
    if !matches!(kind, "auth" | "error" | "stuck") {
        return;
    }
    if let Some(service) = service_name(&state["service"]) {
        event["service"] = json!(service);
    }
    if kind == "stuck" {
        if let Some(code) = fixed_name(&state["hold_reason"]) {
            event["reason_code"] = json!(code);
        }
        if let Some(seconds) = state["stuck_seconds"].as_u64() {
            event["stuck_seconds"] = json!(seconds);
        }
        return;
    }
    if kind == "auth" {
        if let Some(access @ ("certificate" | "movil" | "permanente")) = state["access"].as_str() {
            event["access"] = json!(access);
        }
        return;
    }
    if let Some(code) = fixed_name(&state["reason"]) {
        event["reason_code"] = json!(code);
    }
    if let Some(page) = fixed_name(&state["stop_page"]) {
        event["stop_page"] = json!(page);
    }
    if let Some(checks) = state["checks"].as_u64() {
        event["checks"] = json!(checks);
    }
}
/// The Telegram text of a sign-in or a stopped search: what is going on and what to do. `None` for every other
/// event (office and booking keep their own texts).
fn situation_message(kind: &str, event: &Value, language: &str, state: &Value) -> Option<String> {
    if !matches!(kind, "auth" | "error" | "stuck") {
        return None;
    }
    let profile = text(event, "profile", "");
    let province = text(event, "province", "");
    let mut head = vec![format!("{}: {profile}", tr("Профиль", language))];
    head.push(match service_name(&state["service"]) {
        Some(service) => format!("{}: {service} · {province}", tr("Услуга", language)),
        None => format!("{}: {province}", tr("Провинция", language)),
    });
    let mut blocks: Vec<String> = Vec::new();
    if kind == "stuck" {
        let reason = fixed_name(&state["hold_reason"]).unwrap_or("");
        let (title, what, todo) = match reason {
            "no_handler_for_page" | "unknown_page_persisted" => (
                "Нужна ваша помощь: страница не распознана",
                "Бот остановился: он не узнаёт открытую страницу сайта.",
                "в окне Camoufox сами выполните шаг на этой странице (нажмите нужную кнопку или вернитесь на страницу поиска).",
            ),
            "dispatched_page_unchanged" | "action_not_confirmed" | "action_already_attempted" | "request_already_attempted" | "wait_action_already_attempted" => (
                "Нужна ваша помощь: бот остановился",
                "Бот нажал кнопку, но страница не изменилась.",
                "нажмите её сами в окне Camoufox.",
            ),
            "page_unresponsive" => (
                "Нужна ваша помощь: страница не отвечает",
                "Страница в браузере перестала отвечать боту. Чаще всего так бывает, когда в браузере открыто окно, которое ждёт вас: выбор сертификата, вход или сообщение сайта.",
                "подтвердите или закройте это окно в окне Camoufox.",
            ),
            _ => (
                "Нужна ваша помощь: бот остановился",
                "На странице нет того, что ждёт бот.",
                "вернитесь на страницу поиска в окне Camoufox.",
            ),
        };
        let goes_on = if reason == "page_unresponsive" {
            "Как только страница снова ответит, бот сам продолжит поиск, запускать ничего не нужно."
        } else {
            "Когда страница станет боту знакомой, он сам продолжит поиск, запускать ничего не нужно."
        };
        blocks.push(format!("✋ {}", tr(title, language)));
        blocks.push(head.join("\n"));
        blocks.push(format!(
            "{}\n{}: {}\n{}",
            tr(what, language),
            tr("Что сделать", language),
            tr(todo, language),
            tr(goes_on, language)
        ));
    } else if kind == "auth" {
        let (method, instruction) = match state["access"].as_str() {
            Some("certificate") => (Some("сертификат"), "в окне Camoufox выберите сертификат и подтвердите."),
            Some("movil") => (Some("Cl@ve Móvil"), "подтвердите вход в приложении Cl@ve на телефоне."),
            Some("permanente") => (Some("Cl@ve Permanente"), "введите PIN Cl@ve в окне Camoufox."),
            _ => (None, "в окне Camoufox завершите вход."),
        };
        let title = match method {
            Some(method) => tr("Нужен вход: {method}", language).replace("{method}", &tr(method, language)),
            None => tr("Нужен вход", language),
        };
        blocks.push(format!("🔐 {title}"));
        blocks.push(head.join("\n"));
        blocks.push(format!("{}: {}\n{}", tr("Что сделать", language), tr(instruction, language), tr("Поиск продолжится сам после входа.", language)));
    } else {
        let time = state["at"].as_str().filter(|at| at.len() == 5 && at.bytes().enumerate().all(|(i, b)| if i == 2 { b == b':' } else { b.is_ascii_digit() }));
        let checks = state["checks"].as_u64();
        match (time, checks) {
            (Some(time), Some(checks)) => head.push(format!(
                "{} · {}",
                tr("Остановка в {time}", language).replace("{time}", time),
                tr("проверок за этот запуск: {checks}", language).replace("{checks}", &checks.to_string())
            )),
            (Some(time), None) => head.push(tr("Остановка в {time}", language).replace("{time}", time)),
            (None, Some(checks)) => head.push(tr("Проверок за этот запуск: {checks}", language).replace("{checks}", &checks.to_string())),
            (None, None) => {}
        }
        blocks.push(format!("⚠️ {}", tr("Поиск остановился", language)));
        blocks.push(head.join("\n"));
        let mut why = Vec::new();
        if let Some(title) = fixed_name(&state["stop_page"]).and_then(page_title) {
            why.push(tr("Где: страница «{page}»", language).replace("{page}", &tr(title, language)));
        }
        if !state["reason"].is_null() {
            let reason = match fixed_name(&state["reason"]) {
                Some(code) => match reason_phrase(code) {
                    Some(phrase) => tr(phrase, language),
                    None => tr("неизвестная ошибка ({code})", language).replace("{code}", code),
                },
                None => tr("неизвестная ошибка", language),
            };
            why.push(format!("{}.", tr("Причина: {reason}", language).replace("{reason}", &reason)));
        }
        if !why.is_empty() {
            blocks.push(why.join("\n"));
        }
        blocks.push(tr("Что сделать: откройте SantaCita и нажмите «Запустить».", language));
    }
    blocks.push("SantaCita".to_owned());
    Some(blocks.join("\n\n"))
}
pub mod office_choice;
mod telegram_updates;
mod calendar_choice;
pub mod clave_prompt;
mod outbox;
mod captcha_prompt;
mod day_prompt;
pub mod bot_control;

#[derive(Clone)]
pub struct Telegram {
    token: zeroize::Zeroizing<String>,
    api_base: String,
}
impl Telegram {
    pub fn new(token: &str) -> Result<Self, NotificationError> {
        static TOKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[0-9]{5,}:[A-Za-z0-9_-]+$").unwrap());
        if !TOKEN.is_match(token) {
            return Err(NotificationError::InvalidConfig);
        }
        Ok(Self {
            token: zeroize::Zeroizing::new(token.into()),
            api_base: "https://api.telegram.org".into(),
        })
    }
    fn request(&self, method: &str, data: Value) -> Result<NotificationRequest, NotificationError> {
        if ![
            "getMe",
            "getWebhookInfo",
            "getUpdates",
            "getChat",
            "sendMessage",
            "answerCallbackQuery",
            "editMessageReplyMarkup",
            "editMessageText",
            "editMessageCaption",
        ]
        .contains(&method)
        {
            return Err(NotificationError::InvalidConfig);
        }
        Ok(NotificationRequest {
            url: format!("{}/bot{}/{method}", self.api_base, *self.token),
            method: "POST",
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Some(serde_json::to_vec(&data).map_err(|_| NotificationError::InvalidConfig)?),
        })
    }
    fn call(
        &self,
        delivery: &HttpDelivery,
        method: &str,
        data: Value,
        current: impl Fn() -> bool,
    ) -> Result<Value, NotificationError> {
        let receipt = delivery.send(&self.request(method, data)?, 1, current)?;
        let response: Value = serde_json::from_slice(receipt.body())
            .map_err(|_| NotificationError::InvalidResponse)?;
        if response["ok"] != true {
            return Err(NotificationError::InvalidResponse);
        }
        response
            .get("result")
            .cloned()
            .ok_or(NotificationError::InvalidResponse)
    }
    /// `sendPhoto` with a PNG and the given text fields (caption, reply_markup, …); returns the sent message.
    fn send_photo(
        &self,
        delivery: &HttpDelivery,
        fields: &[(&str, String)],
        png: &[u8],
        current: impl Fn() -> bool,
    ) -> Result<Value, NotificationError> {
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(NotificationError::InvalidResponse);
        }
        let boundary = uuid::Uuid::new_v4().simple().to_string();
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        }
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
        body.extend_from_slice(png);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = NotificationRequest {
            url: format!("{}/bot{}/sendPhoto", self.api_base, *self.token),
            method: "POST",
            headers: vec![("Content-Type".into(), format!("multipart/form-data; boundary={boundary}"))],
            body: Some(body),
        };
        let result: Value = serde_json::from_slice(delivery.send(&request, 1, current)?.body())
            .map_err(|_| NotificationError::InvalidResponse)?;
        if result["ok"] != true {
            return Err(NotificationError::InvalidResponse);
        }
        result.get("result").cloned().ok_or(NotificationError::InvalidResponse)
    }
    fn bot_id(&self) -> Result<u64, NotificationError> {
        self.token.split_once(':').and_then(|(id, _)| id.parse().ok())
            .ok_or(NotificationError::InvalidConfig)
    }

    pub fn check(&self, delivery: &HttpDelivery) -> Result<Value, NotificationError> {
        let response = self.call(delivery, "getMe", json!({}), || true)?;
        static USER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{5,}$").unwrap());
        if !USER.is_match(text(&response, "username", "")) {
            return Err(NotificationError::InvalidResponse);
        }
        Ok(response)
    }
    pub fn chat(&self, delivery: &HttpDelivery, chat_id: &str) -> Result<Value, NotificationError> {
        static ID: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:-?[0-9]+|@[A-Za-z0-9_]{5,})$").unwrap());
        if !ID.is_match(chat_id) {
            return Err(NotificationError::InvalidConfig);
        }
        recipient_from_chat(&self.call(delivery, "getChat", json!({"chat_id":chat_id}), || true)?)
            .ok_or(NotificationError::InvalidResponse)
    }
    pub fn send(
        &self,
        delivery: &HttpDelivery,
        chat_id: &str,
        message: &str,
        current: impl Fn() -> bool,
    ) -> Result<u128, NotificationError> {
        let request = self.request(
            "sendMessage",
            json!({"chat_id":chat_id,"text":message,"link_preview_options":{"is_disabled":true}}),
        )?;
        let receipt = delivery.send(&request, 3, current)?;
        let response: Value = serde_json::from_slice(receipt.body())
            .map_err(|_| NotificationError::InvalidResponse)?;
        if response["ok"] != true {
            return Err(NotificationError::InvalidResponse);
        }
        Ok(receipt.elapsed_ms)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryOutcome {
    TelegramAccepted,
    Partial,
    Failed,
    Webhook { status: u16, elapsed_ms: u128 },
}
/// Call from a notification worker, never from the flow/browser dispatch thread.
pub fn deliver_intent<B: crate::secrets::Backend>(
    intent: &DeliveryIntent,
    vault: &crate::secrets::Vault<B>,
    http: &HttpDelivery,
) -> Result<DeliveryOutcome, NotificationError> {
    if !intent.cancellation.current() {
        return Err(NotificationError::Stale);
    }
    let secret = vault
        .get(text(&intent.config, "secret_ref", ""))
        .map_err(|_| NotificationError::SecretStorage)?;
    if !intent.cancellation.current() {
        return Err(NotificationError::Stale);
    }
    deliver_with(intent, &secret, http, None)
}
/// Secrets read before the search started (Python 0.3.3): sending never touches the native vault.
pub struct PreparedNotifications {
    profile: String,
    secrets: std::collections::BTreeMap<String, crate::secrets::SecretData>,
}
impl PreparedNotifications {
    pub fn profile(&self) -> &str {
        &self.profile
    }
    pub fn has_secret(&self, reference: &str) -> bool {
        self.secrets.contains_key(reference)
    }
}
/// No secret text: only the failing channel and a coarse error.
#[derive(Debug)]
pub struct PrepareFailure {
    pub channel: &'static str,
    pub error: NotificationError,
}
/// Resolve the secrets of every enabled channel that has events. Channels that are disabled or have no
/// events are not read. `previous` (same profile only) lets an unchanged reference keep its secret.
pub fn prepare_notifications<B: crate::secrets::Backend>(
    profile_id: &str,
    raw_config: &Value,
    vault: &crate::secrets::Vault<B>,
    previous: Option<&PreparedNotifications>,
) -> Result<PreparedNotifications, PrepareFailure> {
    let config = settings(raw_config);
    let previous = previous.filter(|prepared| prepared.profile == profile_id);
    let mut secrets = std::collections::BTreeMap::new();
    for channel in ["telegram", "webhook"] {
        let connection = &config[channel];
        if !yes(connection, "enabled") || connection["events"].as_array().is_none_or(|events| events.is_empty()) {
            continue;
        }
        let reference = text(connection, "secret_ref", "").to_owned();
        if secrets.contains_key(&reference) {
            continue;
        }
        let secret = match previous.and_then(|prepared| prepared.secrets.get(&reference)) {
            Some(kept) => crate::secrets::SecretData::new(kept.value().clone())
                .map_err(|_| PrepareFailure { channel, error: NotificationError::SecretStorage })?,
            None => vault
                .get(&reference)
                .map_err(|_| PrepareFailure { channel, error: NotificationError::SecretStorage })?,
        };
        secrets.insert(reference, secret);
    }
    Ok(PreparedNotifications { profile: profile_id.to_owned(), secrets })
}
pub fn deliver_intent_prepared(
    intent: &DeliveryIntent,
    prepared: &PreparedNotifications,
    http: &HttpDelivery,
) -> Result<DeliveryOutcome, NotificationError> {
    deliver_intent_with_booking_handler(intent, prepared, http, None)
}

pub fn deliver_intent_with_booking_handler(
    intent: &DeliveryIntent,
    prepared: &PreparedNotifications,
    http: &HttpDelivery,
    booking: Option<BookingHandler>,
) -> Result<DeliveryOutcome, NotificationError> {
    if !intent.cancellation.current() {
        return Err(NotificationError::Stale);
    }
    let secret = prepared
        .secrets
        .get(text(&intent.config, "secret_ref", ""))
        .ok_or(NotificationError::SecretStorage)?;
    deliver_with(intent, secret, http, booking)
}
fn deliver_with(
    intent: &DeliveryIntent,
    secret: &crate::secrets::SecretData,
    http: &HttpDelivery,
    booking: Option<BookingHandler>,
) -> Result<DeliveryOutcome, NotificationError> {
    if intent.channel == "telegram" {
        let client = Telegram::new(text(secret.value(), "token", ""))?;
        if let Some(outcome) = deliver_day_prompt(intent, &client, http, &booking) {
            return outcome;
        }
        let calendar = intent.calendar.as_ref()
            .and_then(|details| calendar_choice::Calendar::from_details(details, &intent.language));
        let interactive = calendar.as_ref().and_then(|calendar| calendar.subscribe(&client).ok());
        let calendar_message = calendar.as_ref().map_or_else(String::new, |calendar| {
            calendar.summary(text(&intent.event, "profile", ""))
        });
        let mut messages = std::collections::BTreeMap::new();
        let mut accepted = 0;
        let mut failures = 0;
        for recipient in intent.config["recipients"].as_array().into_iter().flatten() {
            if !intent.cancellation.current() {
                return Err(NotificationError::Stale);
            }
            let id = text(recipient, "id", "");
            let current = || intent.cancellation.current();
            let private = (recipient["type"] == "private").then(|| id.parse::<i64>().ok()).flatten().filter(|chat| *chat > 0);
            let delivered = if let (Some(chat), Some(calendar), Some(_)) = (private, &calendar, &interactive) {
                client.call(http, "sendMessage", json!({
                    "chat_id":chat, "text":calendar_message, "reply_markup":calendar.keyboard()
                }), current).map(|sent| {
                    if let Some(message) = sent["message_id"].as_i64() {
                        messages.insert(chat, (message, telegram_updates::button_deadline()));
                    }
                }).is_ok()
            } else {
                client.send(http, id, &intent.message, current).is_ok()
            };
            if delivered {
                accepted += 1;
            } else {
                failures += 1;
            }
        }
        if let (Some(calendar), Some(subscription)) = (calendar, interactive)
            && !messages.is_empty()
        {
            let http = http.clone();
            let cancellation = intent.cancellation();
            let booking = booking.zip(intent.booking_document.clone());
            let _ = std::thread::Builder::new().name("ceh-telegram-calendar".into()).spawn(move || {
                calendar.listen(client, http, calendar_message, messages, cancellation, subscription, booking);
            });
        }
        if !intent.cancellation.current() {
            return Err(NotificationError::Stale);
        }
        Ok(if failures == 0 {
            DeliveryOutcome::TelegramAccepted
        } else if accepted > 0 {
            DeliveryOutcome::Partial
        } else {
            DeliveryOutcome::Failed
        })
    } else {
        let request = webhook_request(secret.value(), &intent.event)?;
        let attempts = if intent.event["event"] == "error" { 1 } else { 3 };
        let response = http.send(&request, attempts, || intent.cancellation.current())?;
        Ok(DeliveryOutcome::Webhook {
            status: response.status,
            elapsed_ms: response.elapsed_ms,
        })
    }
}

/// A calendar page: the CAPTCHA and the days go to every private recipient at once, from a thread of their own that
/// reads the CAPTCHA from the browser first (and falls back to the list of times when it cannot). Others get the text.
fn deliver_day_prompt(
    intent: &DeliveryIntent, client: &Telegram, http: &HttpDelivery, booking: &Option<BookingHandler>,
) -> Option<Result<DeliveryOutcome, NotificationError>> {
    let (handler, document, details) = (booking.clone()?, intent.booking_document.clone()?, intent.calendar.clone()?);
    if !intent.calendar_days {
        return None;
    }
    let profile = text(&intent.event, "profile", "").to_owned();
    let prompt = day_prompt::DayPrompt::from_details(&details, &profile, &intent.language)?;
    let private = |recipient: &Value| (recipient["type"] == "private")
        .then(|| text(recipient, "id", "").parse::<i64>().ok()).flatten().filter(|chat| *chat > 0);
    let recipients = intent.config["recipients"].as_array().cloned().unwrap_or_default();
    let chats: Vec<i64> = recipients.iter().filter_map(private).collect();
    if chats.is_empty() {
        return None;
    }
    let failures = recipients.iter().filter(|recipient| private(recipient).is_none()
        && client.send(http, text(recipient, "id", ""), &intent.message, || intent.cancellation.current()).is_err()).count();
    let (client, http, cancellation) = (client.clone(), http.clone(), intent.cancellation());
    let (language, expires) = (intent.language.clone(), telegram_updates::button_deadline());
    let spawned = std::thread::Builder::new().name("ceh-telegram-days".into()).spawn(move || {
        let current = || cancellation.current() && Instant::now() < expires;
        if let Some(image) = day_prompt::read_captcha(&handler, &document, expires, current)
            && prompt.run(&client, &http, &chats, &document, image, &handler, expires, cancellation.clone())
        {
            return;
        }
        let Some(calendar) = calendar_choice::Calendar::from_details(&details, &language) else { return };
        let Ok(subscription) = calendar.subscribe(&client) else { return };
        let summary = calendar.summary(&profile);
        let messages = chats.iter().filter_map(|chat| client.call(&http, "sendMessage", json!({
            "chat_id":chat, "text":summary, "reply_markup":calendar.keyboard()
        }), current).ok()?["message_id"].as_i64().map(|message| (*chat, (message, expires)))).collect();
        calendar.listen(client, http, summary, messages, cancellation, subscription, Some((handler, document)));
    });
    Some(match (spawned.is_ok(), failures) {
        (true, 0) => Ok(DeliveryOutcome::TelegramAccepted),
        (true, _) => Ok(DeliveryOutcome::Partial),
        (false, _) => Ok(DeliveryOutcome::Failed),
    })
}

/// Sends the oldest saved notification of `http`'s outbox that is still due (one per call). A function, not a
/// method of the transport: delivering a notice reaches the Telegram calendar, which itself sends through `HttpDelivery`.
pub fn deliver_pending(http: &HttpDelivery, prepared: &PreparedNotifications) -> Result<(), NotificationError> {
    let Some((id, due)) = http.next_due()? else { return Ok(()) };
    let result = match due {
        outbox::Due::Stop(intent) => deliver_intent_prepared(&intent, prepared, http),
        outbox::Due::Confirmation { bot, secret, chat, message } => prepared.secrets.get(&secret)
            .and_then(|value| Telegram::new(text(value.value(), "token", "")).ok())
            .filter(|client| client.bot_id() == Ok(bot))
            .ok_or(NotificationError::SecretStorage)
            .and_then(|client| client.call(http, "sendMessage", json!({"chat_id":chat,"text":message,"protect_content":true}), || true)
                .map(|_| DeliveryOutcome::TelegramAccepted)),
    };
    http.settle_due(id, result)
}

pub struct DeliveryReceipt {
    pub status: u16,
    body: Vec<u8>,
    pub elapsed_ms: u128,
}
impl DeliveryReceipt {
    pub fn body(&self) -> &[u8] {
        &self.body
    }
}
impl Drop for DeliveryReceipt {
    fn drop(&mut self) {
        self.body.zeroize();
    }
}
#[derive(Clone)]
pub struct HttpDelivery {
    client: reqwest::blocking::Client,
    outbox: Option<outbox::Outbox>,
}
pub fn retry_seconds(value: Option<&str>, attempt: u32, now: SystemTime) -> f64 {
    let value = value
        .and_then(|value| {
            value.parse::<f64>().ok().or_else(|| {
                httpdate::parse_http_date(value)
                    .ok()
                    .map(|date| match date.duration_since(now) {
                        Ok(duration) => duration.as_secs_f64(),
                        Err(error) => -error.duration().as_secs_f64(),
                    })
            })
        })
        .unwrap_or(2_f64.powi(attempt.min(30) as i32));
    if value.is_nan() { 1.0 } else { value.max(1.0) }
}
impl HttpDelivery {
    pub fn new() -> Result<Self, NotificationError> {
        Self::configured(true)
    }
    pub fn with_outbox(mut self, root: &std::path::Path, profile: &str, config: &Value) -> Result<Self, NotificationError> {
        self.outbox = Some(outbox::Outbox::open(root, profile, config)?);
        Ok(self)
    }
    /// The oldest saved notification that is still due, with its outbox id.
    fn next_due(&self) -> Result<Option<(i64, outbox::Due)>, NotificationError> {
        self.outbox.as_ref().map_or(Ok(None), outbox::Outbox::next)
    }
    /// Record how the delivery of a saved notification ended.
    fn settle_due(&self, id: i64, result: Result<DeliveryOutcome, NotificationError>) -> Result<(), NotificationError> {
        self.outbox.as_ref().map_or(Ok(()), |outbox| outbox.settle(id, result))
    }
    pub fn persist_terminal(&self, intent: &DeliveryIntent) -> Result<bool, NotificationError> {
        self.outbox.as_ref().map_or(Ok(false), |outbox| outbox.stop(intent))
    }
    fn configured(https_only: bool) -> Result<Self, NotificationError> {
        let client = reqwest::blocking::Client::builder()
            .https_only(https_only)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| NotificationError::Network)?;
        Ok(Self { client, outbox: None })
    }
    pub fn send(
        &self,
        request: &NotificationRequest,
        attempts: u32,
        current: impl Fn() -> bool,
    ) -> Result<DeliveryReceipt, NotificationError> {
        if !(1..=3).contains(&attempts) {
            return Err(NotificationError::InvalidConfig);
        }
        let started = Instant::now();
        for attempt in 0..attempts {
            if !current() {
                return Err(NotificationError::Stale);
            }
            let mut builder = self.client.request(
                if request.method == "GET" {
                    reqwest::Method::GET
                } else {
                    reqwest::Method::POST
                },
                &request.url,
            );
            for (name, value) in &request.headers {
                let mut header = HeaderValue::from_bytes(
                    &value
                        .chars()
                        .map(|c| {
                            u8::try_from(c as u32).map_err(|_| NotificationError::InvalidConfig)
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                )
                .map_err(|_| NotificationError::InvalidConfig)?;
                header.set_sensitive(true);
                builder = builder.header(name, header);
            }
            if let Some(body) = &request.body {
                builder = builder.body(body.clone());
            }
            let mut delay = 2_f64.powi(attempt as i32);
            match builder.send() {
                Ok(response) => {
                    let status = response.status().as_u16();
                    if (200..300).contains(&status) {
                        if response
                            .content_length()
                            .is_some_and(|size| size > RESPONSE_LIMIT)
                        {
                            return Err(NotificationError::TooLarge);
                        }
                        let mut body = Vec::new();
                        if response
                            .take(RESPONSE_LIMIT + 1)
                            .read_to_end(&mut body)
                            .is_err()
                        {
                            body.zeroize();
                            if attempt + 1 == attempts {
                                return Err(NotificationError::Network);
                            }
                        } else {
                            if body.len() as u64 > RESPONSE_LIMIT {
                                body.zeroize();
                                return Err(NotificationError::TooLarge);
                            }
                            if !current() {
                                body.zeroize();
                                return Err(NotificationError::Stale);
                            }
                            return Ok(DeliveryReceipt {
                                status,
                                body,
                                elapsed_ms: started.elapsed().as_millis(),
                            });
                        }
                    } else {
                        delay = retry_seconds(
                            response
                                .headers()
                                .get("retry-after")
                                .and_then(|v| v.to_str().ok()),
                            attempt,
                            SystemTime::now(),
                        );
                        if delay > 60.0
                            || !(status == 429 || status >= 500)
                            || attempt + 1 == attempts
                        {
                            return Err(NotificationError::Http(status));
                        }
                    }
                }
                Err(_) => {
                    if attempt + 1 == attempts {
                        return Err(NotificationError::Network);
                    }
                }
            }
            let end = Instant::now() + Duration::from_secs_f64(delay);
            while Instant::now() < end {
                if !current() {
                    return Err(NotificationError::Stale);
                }
                std::thread::sleep(
                    Duration::from_millis(200).min(end.saturating_duration_since(Instant::now())),
                );
            }
        }
        Err(NotificationError::Network)
    }
}

#[cfg(test)]
mod reason_tests {
    /// Every stop reason reaches Telegram in the chosen language; the codes are read from `reason_phrase`.
    #[test]
    fn every_stop_reason_is_translated() {
        // A Windows checkout ends lines with CRLF.
        let source = include_str!("notifications.rs").replace("\r\n", "\n");
        let start = source.find("fn reason_phrase").unwrap();
        let body = &source[start..start + source[start..].find("\n}\n").unwrap()];
        let codes: Vec<&str> = body
            .lines()
            .filter_map(|line| line.trim().strip_prefix('"'))
            .filter_map(|line| line.split('"').next())
            .collect();
        assert!(codes.len() > 15, "only {} codes read", codes.len());
        for code in codes {
            let phrase = super::reason_phrase(code).unwrap();
            for language in ceh_core::i18n::catalog_languages() {
                assert_ne!(super::tr(phrase, language), phrase, "{language}: {code}");
            }
        }
    }
}
#[cfg(test)]
mod telegram_method_tests {
    use super::Telegram;
    #[test]
    fn the_captcha_prompts_may_call_every_method_they_use() {
        let telegram = Telegram::new("123456:FICTITIOUS").unwrap();
        for method in ["sendMessage", "answerCallbackQuery", "editMessageReplyMarkup", "editMessageText", "editMessageCaption"] {
            assert!(telegram.request(method, serde_json::json!({})).is_ok(), "{method}");
        }
        assert!(telegram.request("deleteWebhook", serde_json::json!({})).is_err());
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::{
        io::Write,
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };
    fn server(response: Vec<u8>) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut bytes = vec![0; 8192];
            let n = socket.read(&mut bytes).unwrap();
            bytes.truncate(n);
            socket.write_all(&response).unwrap();
            bytes
        });
        (url, handle)
    }
    fn request(url: String) -> NotificationRequest {
        NotificationRequest {
            url,
            method: "POST",
            headers: vec![("X-Private".into(), "FICTITIOUS".into())],
            body: Some(b"{}".to_vec()),
        }
    }
    #[test]
    fn local_delivery_is_bounded_and_sends_headers() {
        let (url, server) =
            server(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec());
        let delivery = HttpDelivery::configured(false).unwrap();
        let receipt = delivery.send(&request(url), 1, || true).unwrap();
        assert_eq!(receipt.body(), b"{}");
        let received = String::from_utf8(server.join().unwrap()).unwrap();
        assert!(received.to_lowercase().contains("x-private: fictitious"));
    }
    #[test]
    fn redirect_is_returned_without_forwarding_credentials() {
        let (url,server)=server(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        let error = HttpDelivery::configured(false)
            .unwrap()
            .send(&request(url), 3, || true)
            .err();
        assert_eq!(error, Some(NotificationError::Http(302)));
        server.join().unwrap();
    }
    #[test]
    fn oversized_response_fails_and_stale_does_not_connect() {
        let (url, server) = server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 262145\r\nConnection: close\r\n\r\n".to_vec(),
        );
        let delivery = HttpDelivery::configured(false).unwrap();
        assert_eq!(
            delivery.send(&request(url), 1, || true).err(),
            Some(NotificationError::TooLarge)
        );
        server.join().unwrap();
        assert_eq!(
            delivery
                .send(&request("http://127.0.0.1:1".into()), 3, || false)
                .err(),
            Some(NotificationError::Stale)
        );
    }
    #[test]
    fn existing_telegram_webhook_prevents_pairing_without_changes() {
        let body = br#"{"ok":true,"result":{"url":"https://existing.example.test"}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            std::str::from_utf8(body).unwrap()
        )
        .into_bytes();
        let (url, server) = server(response);
        let mut telegram = Telegram::new("123456:FICTITIOUS").unwrap();
        telegram.api_base = url;
        assert_eq!(
            Pairing::begin(&telegram, &HttpDelivery::configured(false).unwrap(), 0)
                .err(),
            Some(NotificationError::ExistingWebhook)
        );
        let request = String::from_utf8(server.join().unwrap()).unwrap();
        assert!(request.contains("/getWebhookInfo"));
        assert!(!request.contains("deleteWebhook"));
    }
    #[test]
    fn retryable_http_response_retries_only_within_attempt_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut paths = Vec::new();
            for status in [503, 200] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut bytes = [0; 4096];
                let size = socket.read(&mut bytes).unwrap();
                paths.push(String::from_utf8_lossy(&bytes[..size]).to_string());
                write!(socket,"HTTP/1.1 {status} Status\r\nRetry-After: 0\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
            }
            paths
        });
        let receipt = HttpDelivery::configured(false)
            .unwrap()
            .send(&request(url), 3, || true)
            .unwrap();
        assert_eq!(receipt.status, 200);
        assert_eq!(server.join().unwrap().len(), 2);
    }
    #[test]
    fn truncated_success_body_is_retried_as_network_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(3);
            let mut count = 0;
            while count < 2 && Instant::now() < end {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(1)))
                            .unwrap();
                        let mut data = [0; 4096];
                        let _ = socket.read(&mut data);
                        let response = if count == 0 {
                            "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nx"
                        } else {
                            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
                        };
                        socket.write_all(response.as_bytes()).unwrap();
                        count += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(error) => panic!("local listener: {error}"),
                }
            }
            count
        });
        let result = HttpDelivery::configured(false)
            .unwrap()
            .send(&request(url), 2, || true);
        let count = server.join().unwrap();
        assert!(result.is_ok());
        assert_eq!(count, 2);
    }
    #[test]
    fn cancellation_interrupts_retry_wait() {
        let current = Arc::new(AtomicBool::new(true));
        let (url,server)=server(b"HTTP/1.1 503 Unavailable\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        let flag = current.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(false, Ordering::SeqCst);
        });
        let started = Instant::now();
        assert_eq!(
            HttpDelivery::configured(false)
                .unwrap()
                .send(&request(url), 3, || current.load(Ordering::SeqCst))
                .err(),
            Some(NotificationError::Stale)
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        server.join().unwrap();
        stopper.join().unwrap();
    }
}
