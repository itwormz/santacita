//! Private Telegram search controls. The desktop controller owns all actions.
use super::{
    HttpDelivery, NotificationError, Telegram, settings,
    telegram_updates::{BUTTON_LIFETIME, Subscription, button_deadline, private_callback},
    text, tr,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Status,
    Back,
    Start,
    Pause,
    Resume,
    Stop,
    TryNow,
    StartOver,
    Reset,
}

impl Action {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Status => ("ℹ️", "Статус"),
            Self::Back => ("↩", "Назад"),
            Self::Start => ("▶️", "Запустить"),
            Self::Pause => ("⏸️", "Пауза"),
            Self::Resume => ("▶️", "Продолжить"),
            Self::Stop => ("⏹️", "Остановить"),
            Self::TryNow => ("⚡", "Попробовать сейчас"),
            Self::StartOver => ("↩️", "Начать с начала"),
            Self::Reset => ("🔄", "Сбросить сессию"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Back => "back",
            Self::Start => "start",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Stop => "stop",
            Self::TryNow => "try",
            Self::StartOver => "start_over",
            Self::Reset => "reset",
        }
    }
}

pub struct Status {
    pub label: &'static str,
    pub actions: Vec<Action>,
    pub details: StatusDetails,
}
/// What shows that the search really works: its browser, how long it runs, how many checks it made and when it last did
/// something, the page it is on and when it checks again, and today's attempts. Fixed names and numbers only.
#[derive(Default)]
pub struct StatusDetails {
    pub browser: Option<&'static str>,
    pub running_seconds: Option<u64>,
    pub checks: Option<u64>,
    /// Seconds since the search last did something (read a page, acted, waited out a wait).
    pub last_action_seconds: Option<u64>,
    /// The page kind (`applicant_no_slots`, …).
    pub page: Option<String>,
    pub next_check_seconds: Option<u64>,
    /// Attempts left today and today's target.
    pub attempts: Option<(u32, u32)>,
    /// The office's last lot (Recogida de TIE), once the search has read it.
    pub lot: Option<String>,
    /// Why the search stopped (the app's stop code).
    pub stop_reason: Option<String>,
}
/// "1 ч 12 мин", "2 мин", "40 с" in the menu's language.
fn duration(seconds: u64, language: &str) -> String {
    let (hours, minutes) = (seconds / 3600, seconds % 3600 / 60);
    if hours > 0 {
        format!("{hours} {} {minutes} {}", tr("ч", language), tr("мин", language))
    } else if minutes > 0 {
        format!("{minutes} {}", tr("мин", language))
    } else {
        format!("{seconds} {}", tr("с", language))
    }
}
impl StatusDetails {
    /// The lines under the status heading, translated.
    pub fn lines(&self, language: &str) -> Vec<String> {
        let fill = |text: &str, pairs: &[(&str, String)]| {
            pairs.iter().fold(tr(text, language), |line, (key, value)| line.replace(&format!("{{{key}}}"), value))
        };
        let mut lines = Vec::new();
        if let Some(browser) = self.browser {
            match self.running_seconds {
                Some(seconds) => lines.push(fill("{browser} · работает {duration}", &[("browser", browser.into()), ("duration", duration(seconds, language))])),
                None => lines.push(browser.to_owned()),
            }
        }
        if let Some(count) = self.checks {
            lines.push(fill("Проверок: {count}", &[("count", count.to_string())]));
        }
        if let Some(ago) = self.last_action_seconds {
            lines.push(fill("Последнее действие: {ago} назад", &[("ago", duration(ago, language))]));
        }
        if let Some(page) = self.page.as_deref().and_then(super::page_title) {
            let page = tr(page, language);
            lines.push(match self.next_check_seconds {
                Some(seconds) => fill("Сейчас: {page}, следующая проверка через {in}", &[("page", page), ("in", duration(seconds, language))]),
                None => fill("Сейчас: {page}", &[("page", page)]),
            });
        }
        if let Some((left, target)) = self.attempts {
            lines.push(fill("Попыток сегодня: осталось {left} из {target}", &[("left", left.to_string()), ("target", target.to_string())]));
        }
        if let Some(lot) = self.lot.as_deref() {
            lines.push(fill("Последний лот: {lot}", &[("lot", lot.to_owned())]));
        }
        if let Some(code) = self.stop_reason.as_deref() {
            // A stop code without a phrase is shown as it is rather than dropped.
            let reason = super::reason_phrase(code).map_or_else(|| code.to_owned(), |phrase| {
                super::with_browser_name(&tr(phrase, language), self.browser.unwrap_or("Camoufox"))
            });
            lines.push(fill("Причина: {reason}", &[("reason", reason)]));
        }
        lines
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelPurpose {
    Collapsed,
    Status,
    ConfirmReset,
}

struct Panel {
    id: i64,
    prefix: String,
    expires: Instant,
    actions: Vec<Action>,
    confirming_reset: bool,
    /// The start message is a picture: its text cannot be edited, the menu opens as a new message.
    photo: bool,
}

/// The picture of the start message.
const START_IMAGE: &[u8] = include_bytes!("../../../../assets/telegram-start.png");

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Panel {
    fn resolve(&self, message: i64, data: &str, now: Instant) -> Option<Action> {
        if self.id != message || now >= self.expires {
            return None;
        }
        let key = data.strip_prefix(&self.prefix)?;
        if self.confirming_reset {
            return match key {
                "confirm" => Some(Action::Reset),
                "status" => Some(Action::Status),
                _ => None,
            };
        }
        self.actions
            .iter()
            .copied()
            .find(|action| action.key() == key)
    }
}

pub struct ControlChannel {
    telegram: Telegram,
    recipients: BTreeSet<i64>,
}

fn chat_message(update: &Value) -> Option<i64> {
    let message = &update["message"];
    let chat = message["chat"]["id"].as_i64()?;
    let timestamp = message["date"].as_u64()?;
    let age = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .checked_sub(timestamp)?;
    (chat > 0
        && age < BUTTON_LIFETIME.as_secs()
        && message["chat"]["type"] == "private"
        && message["from"]["id"].as_i64() == Some(chat)
        && matches!(message["text"].as_str(), Some("/menu" | "/status")))
    .then_some(chat)
}

/// What the bot does in this chat, shown under the picture when a search starts.
const START_TEXT: &str = "Здесь я напишу, когда понадобится ваше участие:

🔐 вход через Cl@ve — ссылка и проверочный код;

🏢 выбор офиса — кнопки с офисами, которые предложил сайт;

📅 найденная сита — выберите время прямо здесь;

🧩 CAPTCHA — ответьте кодом с картинки, остальное я заполню сам;

⚠️ остановка или ошибка — сразу сообщу.

☰ «Меню» или /menu — статус, пауза, остановка и перезапуск поиска.";

pub struct MenuProfile<'a> {
    pub label: &'a str,
    pub language: &'a str,
}

struct PanelRequest<'a> {
    chat: i64,
    status: Status,
    purpose: PanelPurpose,
    notice: &'a str,
    previous_message: Option<i64>,
}

impl ControlChannel {
    pub fn from_config<B: crate::secrets::Backend>(
        raw: &Value,
        vault: &crate::secrets::Vault<B>,
    ) -> Option<Self> {
        let config = settings(raw);
        let channel = &config["telegram"];
        if channel["enabled"] != true {
            return None;
        }
        let recipients: BTreeSet<_> = channel["recipients"]
            .as_array()?
            .iter()
            .filter(|recipient| recipient["type"] == "private")
            .filter_map(|recipient| recipient["id"].as_str()?.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .collect();
        if recipients.is_empty() {
            return None;
        }
        let secret = vault.get(text(channel, "secret_ref", "")).ok()?;
        let telegram = Telegram::new(text(secret.value(), "token", "")).ok()?;
        Some(Self {
            telegram,
            recipients,
        })
    }

    pub fn run(
        &self,
        http: &HttpDelivery,
        profile: &MenuProfile<'_>,
        current: impl Fn() -> bool,
        status: impl Fn() -> Status,
        announce_start: impl Fn() -> bool,
        execute: impl Fn(Action) -> bool,
    ) {
        let recipients = self.recipients.clone();
        let Ok(subscription) = Subscription::new(&self.telegram, move |update| {
            if let Some(chat) = chat_message(update) {
                recipients.contains(&chat)
            } else {
                private_callback(update).is_some_and(|(chat, _, _, data)| {
                    recipients.contains(&chat) && data.starts_with("ctrl:")
                })
            }
        }) else {
            return;
        };
        let mut panels = BTreeMap::<i64, Panel>::new();
        loop {
            if !current() {
                return;
            }
            match self
                .telegram
                .call(http, "getWebhookInfo", json!({}), &current)
            {
                Ok(info) if info["url"].as_str() == Some("") => break,
                Err(NotificationError::Network | NotificationError::Http(429 | 500..=599)) => {
                    std::thread::sleep(Duration::from_secs(2));
                }
                _ => return,
            }
        }
        while current() {
            if announce_start() {
                for &chat in &self.recipients {
                    if let Some(old) = panels.remove(&chat) {
                        self.clear(http, chat, old.id);
                    }
                    if let Ok(panel) = self.send_start(http, profile, chat, &current) {
                        panels.insert(chat, panel);
                    }
                }
            }
            if let Ok(updates) = subscription.updates(&self.telegram, http, &current) {
                for update in updates {
                    if !current() {
                        break;
                    }
                    let (chat, purpose, notice, previous_message) = if let Some(chat) = chat_message(&update)
                    {
                        (chat, PanelPurpose::Status, "", None)
                    } else {
                        let Some((chat, message, callback, data)) = private_callback(&update)
                        else {
                            continue;
                        };
                        let panel = panels.get(&chat);
                        let action =
                            panel.and_then(|panel| panel.resolve(message, data, Instant::now()));
                        let allowed = action.filter(|action| {
                            matches!(action, Action::Status | Action::Back) || status().actions.contains(action)
                        });
                        let _ = self.telegram.call(http, "answerCallbackQuery", json!({
                            "callback_query_id": callback,
                            "text": if allowed.is_none() { tr("Команда недоступна. Откройте /menu.", profile.language) } else { String::new() }
                        }), &current);
                        let Some(action) = allowed else { continue };
                        let confirm = action == Action::Reset
                            && !panel.is_some_and(|panel| panel.confirming_reset);
                        let notice = if confirm || matches!(action, Action::Status | Action::Back) {
                            ""
                        } else if current()
                            && panel.is_some_and(|panel| Instant::now() < panel.expires)
                            && execute(action)
                        {
                            "Команда принята."
                        } else {
                            "Команда не выполнена."
                        };
                        let purpose = if confirm {
                            PanelPurpose::ConfirmReset
                        } else if action == Action::Back {
                            PanelPurpose::Collapsed
                        } else {
                            PanelPurpose::Status
                        };
                        let edit = !panel.is_some_and(|panel| panel.photo);
                        (chat, purpose, notice, edit.then_some(message))
                    };
                    if previous_message.is_none() && let Some(old) = panels.remove(&chat) {
                        self.clear(http, chat, old.id);
                    }
                    if let Ok(panel) = self.send_panel(
                        http,
                        profile,
                        PanelRequest { chat, status: status(), purpose, notice, previous_message },
                        &current,
                    ) {
                        panels.insert(chat, panel);
                    }
                }
            }
            panels.retain(|chat, panel| {
                if Instant::now() < panel.expires {
                    return true;
                }
                self.clear(http, *chat, panel.id);
                false
            });
            std::thread::sleep(Duration::from_millis(650));
        }
        for (chat, panel) in panels {
            self.clear(http, chat, panel.id);
        }
    }

    fn send_panel(
        &self,
        http: &HttpDelivery,
        profile: &MenuProfile<'_>,
        request: PanelRequest<'_>,
        current: impl Fn() -> bool,
    ) -> Result<Panel, NotificationError> {
        let PanelRequest { chat, status, purpose, notice, previous_message } = request;
        let MenuProfile { label: profile, language } = *profile;
        let prefix = format!("ctrl:{}:", uuid::Uuid::new_v4().simple());
        let button = |(icon, label), key| json!({"text":format!("{icon} {}", tr(label, language)), "callback_data":format!("{prefix}{key}")});
        let collapsed = purpose == PanelPurpose::Collapsed;
        let mut actions = if collapsed { vec![] } else { status.actions };
        actions.insert(0, Action::Status);
        if !collapsed {
            actions.push(Action::Back);
        }
        let confirming_reset = purpose == PanelPurpose::ConfirmReset;
        let (heading, rows) = if confirming_reset {
            (
                tr("Подтвердите сброс сессии.", language),
                vec![vec![
                    button(Action::Reset.label(), "confirm"),
                    button(("✕", "Отмена"), "status"),
                ]],
            )
        } else {
            (
                tr(status.label, language),
                actions
                    .iter()
                    .map(|action| {
                        let label = if collapsed { ("☰", "Меню") } else { action.label() };
                        vec![button(label, action.key())]
                    })
                    .collect(),
            )
        };
        let icon = match purpose {
            PanelPurpose::Status | PanelPurpose::Collapsed => "ℹ️",
            PanelPurpose::ConfirmReset => "⚠️",
        };
        let mut message = format!("{icon} SantaCita · {profile}\n{heading}");
        // Only the open menu shows the numbers: a folded one stays up for a while and would show old ones.
        if purpose == PanelPurpose::Status {
            for line in status.details.lines(language) {
                message.push('\n');
                message.push_str(&line);
            }
        }
        if !notice.is_empty() {
            let icon = if notice == "Команда принята." { "✅" } else { "⚠️" };
            message.push_str(&format!("\n{icon} {}", tr(notice, language)));
        }
        let mut payload = json!({
            "chat_id":chat, "text":message, "reply_markup":{"inline_keyboard":rows}
        });
        let (method, id) = if let Some(id) = previous_message {
            payload["message_id"] = json!(id);
            ("editMessageText", Some(id))
        } else {
            ("sendMessage", None)
        };
        let sent = self.telegram.call(http, method, payload, current)?;
        let id = id.or_else(|| sent["message_id"].as_i64()).ok_or(NotificationError::InvalidResponse)?;
        Ok(Panel {
            id,
            prefix,
            expires: button_deadline(),
            actions,
            confirming_reset,
            photo: false,
        })
    }

    /// The first message of a search: the picture, what the bot does here and the menu button.
    fn send_start(
        &self,
        http: &HttpDelivery,
        profile: &MenuProfile<'_>,
        chat: i64,
        current: impl Fn() -> bool,
    ) -> Result<Panel, NotificationError> {
        let MenuProfile { label, language } = *profile;
        let prefix = format!("ctrl:{}:", uuid::Uuid::new_v4().simple());
        let caption = format!(
            "🔎 <b>SantaCita</b> · {}\n<b>{}</b>\n\n{}",
            html(label),
            html(&tr("Поиск запущен", language)),
            html(&tr(START_TEXT, language)),
        );
        let keyboard = json!({"inline_keyboard":[[{
            "text":format!("☰ {}", tr("Меню", language)), "callback_data":format!("{prefix}{}", Action::Status.key())
        }]]});
        let fields = [("chat_id", chat.to_string()), ("caption", caption), ("parse_mode", "HTML".into()),
            ("reply_markup", keyboard.to_string())];
        let sent = self.telegram.send_photo(http, &fields, START_IMAGE, current)?;
        Ok(Panel {
            id: sent["message_id"].as_i64().ok_or(NotificationError::InvalidResponse)?,
            prefix,
            expires: button_deadline(),
            actions: vec![Action::Status],
            confirming_reset: false,
            photo: true,
        })
    }

    fn clear(&self, http: &HttpDelivery, chat: i64, message: i64) {
        let _ = self.telegram.call(
            http,
            "editMessageReplyMarkup",
            json!({
                "chat_id":chat,"message_id":message,"reply_markup":{"inline_keyboard":[]}
            }),
            || true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_text_is_translated() {
        for language in ceh_core::i18n::catalog_languages() {
            assert_ne!(tr(START_TEXT, language), START_TEXT, "{language}");
        }
    }

    #[test]
    fn the_status_shows_that_the_search_works() {
        let details = StatusDetails {
            browser: Some("Firefox"),
            running_seconds: Some(4320),
            checks: Some(34),
            last_action_seconds: Some(125),
            page: Some("applicant_no_slots".into()),
            next_check_seconds: Some(40),
            attempts: Some((210, 250)),
            lot: Some("2026/209".into()),
            stop_reason: None,
        };
        assert_eq!(details.lines("ru"), [
            "Firefox · работает 1 ч 12 мин",
            "Проверок: 34",
            "Последнее действие: 2 мин назад",
            "Сейчас: Форма заявителя · сит нет, следующая проверка через 40 с",
            "Попыток сегодня: осталось 210 из 250",
            "Последний лот: 2026/209",
        ]);
        assert_eq!(details.lines("en")[0], "Firefox · running for 1 h 12 min");
        let stopped = StatusDetails { browser: Some("Chrome"), stop_reason: Some("browser_profile_busy".into()), ..Default::default() };
        assert_eq!(stopped.lines("ru").last().unwrap(), "Причина: браузер прежнего поиска ещё открыт");
        assert!(StatusDetails::default().lines("ru").is_empty());
        // A browser-less detail says nothing, even when it knows how long the search ran.
        assert!(StatusDetails { running_seconds: Some(4320), ..Default::default() }.lines("ru").is_empty());
        let repeat = StatusDetails { stop_reason: Some("repeat_request_unsafe".into()), ..Default::default() };
        assert_eq!(repeat.lines("ru"), ["Причина: повторить запрос на этой странице небезопасно"]);
        let unknown = StatusDetails { stop_reason: Some("some_new_code".into()), ..Default::default() };
        assert_eq!(unknown.lines("ru"), ["Причина: some_new_code"], "a code without a phrase is shown, not dropped");
    }

    #[test]
    fn panel_is_bound_to_its_message_and_expires_at_five_minutes() {
        let sent = Instant::now();
        let panel = Panel {
            id: 8,
            prefix: "ctrl:test:".into(),
            expires: sent + BUTTON_LIFETIME,
            actions: vec![Action::Reset, Action::Back],
            confirming_reset: false,
            photo: false,
        };
        assert!(
            panel.resolve(8, "ctrl:test:reset", sent + Duration::from_secs(299))
                == Some(Action::Reset)
        );
        assert!(
            panel
                .resolve(8, "ctrl:test:reset", sent + Duration::from_secs(300))
                .is_none()
        );
        assert!(panel.resolve(9, "ctrl:test:reset", sent).is_none());
        assert!(panel.resolve(8, "ctrl:test:confirm", sent).is_none());
        assert!(panel.resolve(8, "ctrl:test:back", sent) == Some(Action::Back));
        let confirmed = Panel {
            confirming_reset: true,
            ..panel
        };
        assert!(confirmed.resolve(8, "ctrl:test:confirm", sent) == Some(Action::Reset));
        assert!(confirmed.resolve(8, "ctrl:test:reset", sent).is_none());
        assert!(confirmed.resolve(8, "ctrl:test:back", sent).is_none());
    }
}
