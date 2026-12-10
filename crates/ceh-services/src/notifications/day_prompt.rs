//! A calendar page in Telegram: the CAPTCHA comes at once with the days of the table; choosing a day is optional.
//! The code books a free time of that day, which the app picks on the page right after pressing the day.
use super::captcha_prompt::{RESULT_GRACE, clear_decline, private_text, restart_button, send_photo, settle, valid_code};
use super::telegram_updates::{Subscription, private_callback};
use super::{BookingAction, BookingHandler, BookingRequest, Cancellation, HttpDelivery, Telegram, tr};
use ceh_core::booking::{BookingTarget, Offer, normalize_booking_details};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const WEEKDAYS: [&str; 7] = ["Понедельник", "Вторник", "Среда", "Четверг", "Пятница", "Суббота", "Воскресенье"];
const MONTHS: [&str; 12] = [
    "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря",
];
/// How long a typed code may take to reach a result on the page: the day's reload, the clicks and the review.
const FILL_BUDGET: Duration = Duration::from_secs(45);

/// "Вторник, 15 декабря" in the person's language; the date as it came when it cannot be read.
fn day_name(date: &str, language: &str) -> String {
    let parts: Vec<_> = date.split('-').filter_map(|part| part.parse::<i32>().ok()).collect();
    let [year, month, day] = parts[..] else { return date.to_owned() };
    let Some(civil) = i8::try_from(month).ok().zip(i8::try_from(day).ok())
        .and_then(|(month, day)| ceh_core::time::civil::Date::from_ymd_opt(year, month, day)) else {
        return date.to_owned();
    };
    tr("{weekday}, {day} {month}", language)
        .replace("{weekday}", &tr(WEEKDAYS[usize::try_from(civil.weekday_number() - 1).unwrap_or(0)], language))
        .replace("{day}", &day.to_string())
        .replace("{month}", &tr(MONTHS[usize::try_from(month - 1).unwrap_or(0)], language))
}

/// The day a code books: any day of the table, one of them, or none yet after the chosen one ran out.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Choice {
    Any,
    Day(String),
    Pending,
}

pub(super) struct DayPrompt {
    /// The days of the table that had free times, with how many.
    days: Vec<(String, usize)>,
    office: Option<String>,
    profile: String,
    language: String,
    prefix: String,
    choice: Choice,
    /// A line above the instructions: why the person has to choose again.
    note: Option<String>,
    /// A code that waits for a day after the chosen one ran out.
    waiting: Option<zeroize::Zeroizing<String>>,
}

impl DayPrompt {
    pub(super) fn from_details(details: &Value, profile: &str, language: &str) -> Option<Self> {
        let days: Vec<_> = super::calendar_choice::calendar_days(details).into_iter()
            .map(|(day, times)| (day, times.len())).filter(|(_, free)| *free > 0).collect();
        (!days.is_empty()).then(|| Self {
            days,
            office: normalize_booking_details(&json!({"office":details["office"]})).office,
            profile: profile.to_owned(),
            language: language.to_owned(),
            prefix: format!("day:{}:", uuid::Uuid::new_v4().simple()),
            choice: Choice::Any,
            note: None,
            waiting: None,
        })
    }

    fn label(&self, day: &str, free: usize) -> String {
        format!("{}  ·  {}", day_name(day, &self.language),
            tr("свободно {count}", &self.language).replace("{count}", &free.to_string()))
    }

    pub(super) fn caption(&self) -> String {
        let t = |text| tr(text, &self.language);
        let mut lines = Vec::new();
        if let Some(note) = &self.note {
            lines.extend([note.clone(), String::new()]);
        }
        lines.push(if self.waiting.is_some() { t("👇 Код получен. Выберите день, и бронь начнётся сразу.") }
            else { t("✍️ Отправьте код с картинки") });
        lines.extend([String::new(), format!("🗓 {}", t("Открыт выбор ситы"))]);
        if !self.profile.is_empty() {
            lines.push(format!("👤 {}", self.profile));
        }
        if let Some(office) = &self.office {
            lines.push(format!("📍 {office}"));
        }
        lines.push(String::new());
        lines.push(match &self.choice {
            Choice::Any => t("📅 День: любой или выберите конкретный"),
            Choice::Day(day) => t("📅 День: {day}").replace("{day}", &day_name(day, &self.language)),
            Choice::Pending => t("📅 День: выберите кнопкой ниже"),
        });
        lines.join("\n")
    }

    pub(super) fn keyboard(&self) -> Value {
        let button = |text: String, action: &str| json!({"text":text,"callback_data":format!("{}{action}", self.prefix)});
        let mark = |chosen: bool, text: String| if chosen { format!("✅ {text}") } else { text };
        let mut rows = vec![vec![button(mark(self.choice == Choice::Any, tr("🎲 Любой день", &self.language)), "any")]];
        // A day's button names its date: a press that comes after the list changed still means that day.
        rows.extend(self.days.iter().map(|(day, free)| {
            vec![button(mark(self.choice == Choice::Day(day.clone()), self.label(day, *free)), day)]
        }));
        rows.push(vec![button(format!("✕ {}", tr("Отказаться от ситы", &self.language)), "decline")]);
        json!({"inline_keyboard":rows})
    }

    /// A pressed button: the new choice, or `None` for one this prompt does not know or a day it no longer offers.
    fn press(&mut self, action: &str) -> Option<()> {
        self.choice = match action {
            "any" => Choice::Any,
            day => Choice::Day(self.days.iter().find(|(listed, _)| listed == day)?.0.clone()),
        };
        self.note = None;
        Some(())
    }

    /// The chosen day has no free time left: it leaves the list, and the person picks another one.
    fn ran_out(&mut self, day: &str) {
        if day.is_empty() {
            self.days.clear();
            return;
        }
        self.days.retain(|(listed, _)| listed != day);
        self.choice = Choice::Pending;
        self.note = Some(tr("⚠️ {day}: свободных нет. Код остался в поле, выберите другой день.", &self.language)
            .replace("{day}", &day_name(day, &self.language)));
    }

    fn target(&self) -> Option<BookingTarget> {
        match &self.choice {
            Choice::Any => Some(BookingTarget::Day(None)),
            Choice::Day(day) => Some(BookingTarget::Day(Some(day.clone()))),
            Choice::Pending => None,
        }
    }

    pub(super) fn subscribe(&self, telegram: &Telegram, chats: Vec<i64>) -> Result<Subscription, super::NotificationError> {
        let prefix = self.prefix.clone();
        Subscription::new(telegram, move |update| {
            private_callback(update).is_some_and(|(_, _, _, data)| data.starts_with(&prefix))
                || chats.iter().any(|chat| private_text(update, *chat).is_some_and(|(_, _, code)| valid_code(code)))
        })
    }

    /// Sends the prompt with the page's CAPTCHA to every private chat and books from the first code that comes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        mut self, telegram: &Telegram, http: &HttpDelivery, chats: &[i64], document: &str, image: String,
        handler: &BookingHandler, expires: Instant, cancellation: Cancellation,
    ) -> bool {
        let current = || cancellation.current() && Instant::now() < expires;
        let Ok(subscription) = self.subscribe(telegram, chats.to_vec()) else { return false };
        let mut prompts = BTreeMap::new();
        for chat in chats {
            if let Ok(message) = send_photo(telegram, http, *chat, &image, &self.caption(), &self.keyboard(), current) {
                prompts.insert(*chat, message);
            }
        }
        if prompts.is_empty() {
            return false;
        }
        // The caption and the buttons follow the choice. A prompt that cannot be changed is sent again and the old
        // one loses its buttons; a chat where neither works no longer takes codes for this page.
        let refresh = |prompt: &Self, prompts: &mut BTreeMap<i64, i64>| {
            for (chat, message) in prompts.clone() {
                let refreshed = refreshed(
                    || telegram.call(http, "editMessageCaption", json!({"chat_id":chat,"message_id":message,
                        "caption":prompt.caption(),"reply_markup":prompt.keyboard()}), current).is_ok(),
                    || send_photo(telegram, http, chat, &image, &prompt.caption(), &prompt.keyboard(), current).ok(),
                );
                match refreshed {
                    Refreshed::Edited => {}
                    Refreshed::Resent(new) => {
                        clear_decline(telegram, http, chat, message);
                        prompts.insert(chat, new);
                    }
                    Refreshed::Lost => {
                        clear_decline(telegram, http, chat, message);
                        prompts.remove(&chat);
                    }
                }
            }
            !prompts.is_empty()
        };
        let close = |prompts: &BTreeMap<i64, i64>| for (chat, message) in prompts {
            clear_decline(telegram, http, *chat, *message);
        };
        while current() {
            let Ok(updates) = subscription.updates(telegram, http, current) else {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            };
            for update in updates {
                // The chat a code or button comes from, with the code to book from (`None`: a pressed day only).
                let (chat, code) = if let Some((sender, source, callback, data)) = private_callback(&update) {
                    let Some(action) = data.strip_prefix(&self.prefix) else { continue };
                    if prompts.get(&sender) != Some(&source) || !current() {
                        continue;
                    }
                    let _ = telegram.call(http, "answerCallbackQuery", json!({"callback_query_id":callback}), current);
                    if action == "decline" {
                        close(&prompts);
                        let (result, response) = mpsc::sync_channel(1);
                        let resumed = handler(BookingRequest {
                            action: BookingAction::Decline, document: document.into(), expires, result,
                        }) && response.recv_timeout(Duration::from_secs(30)) == Ok(true);
                        let status = if resumed { "Сита отклонена. Поиск продолжен." }
                            else { "Не удалось подтвердить возобновление поиска. Проверьте статус в /menu." };
                        let _ = telegram.call(http, "sendMessage", json!({"chat_id":sender,"text":tr(status, &self.language)}), || true);
                        return true;
                    }
                    if self.press(action).is_none() {
                        continue;
                    }
                    if !refresh(&self, &mut prompts) {
                        return false;
                    }
                    match self.waiting.take() {
                        Some(code) => (sender, code),
                        None => continue,
                    }
                } else {
                    let Some((chat, message)) = prompts.iter().find_map(|(chat, message)| {
                        private_text(&update, *chat).map(|text| (*chat, (*message, text)))
                    }) else { continue };
                    let (prompt, (reply, id, code)) = message;
                    if !valid_code(code) {
                        continue;
                    }
                    // A code sent after this image answers it, a reply to it too; a reply to an older image does not.
                    if reply.map_or(id <= Some(prompt), |reply| reply != prompt) {
                        let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                            "text":tr("Ответьте на последнее сообщение с изображением CAPTCHA.", &self.language)}), current);
                        continue;
                    }
                    let code = zeroize::Zeroizing::new(code.to_owned());
                    if self.target().is_none() {
                        self.waiting = Some(code);
                        if !refresh(&self, &mut prompts) {
                            return false;
                        }
                        continue;
                    }
                    (chat, code)
                };
                let Some(target) = self.target() else { continue };
                // The code stays typed on the page: another day is booked with it at a press.
                let kept = code.clone();
                match self.book(telegram, http, chat, document, &image, target, code, handler, expires, &cancellation) {
                    Booked::RanOut(day) => {
                        self.ran_out(&day);
                        if self.days.is_empty() {
                            close(&prompts);
                            let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                                "text":tr("😕 Свободных нет ни в один день.", &self.language)}), current);
                            restart_button(telegram, http, chat, document, handler, &self.language, expires, current);
                            return true;
                        }
                        self.waiting = Some(kept);
                        if !refresh(&self, &mut prompts) {
                            return false;
                        }
                    }
                    Booked::Done(next) => {
                        close(&prompts);
                        // A refused code or a new page: a new prompt with its own CAPTCHA and days.
                        if let Some((document, details)) = next
                            && let Ok(details) = serde_json::to_value(details)
                            && let Some(prompt) = Self::from_details(&details, &self.profile, &self.language)
                            && let Some(image) = read_captcha(handler, &document, expires, current)
                        {
                            // The new page is the only one left to book on: never back to the old prompt's offers.
                            if !prompt.run(telegram, http, &[chat], &document, image, handler, expires, cancellation) {
                                let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                                    "text":tr("⚠️ Новую CAPTCHA отправить не удалось. Завершите запись в браузере.", &self.language)}), || true);
                            }
                        }
                        return true;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        close(&prompts);
        true
    }

    /// Types the code and books a free time of the chosen day, reporting each step as its own message.
    #[allow(clippy::too_many_arguments)]
    fn book(
        &self, telegram: &Telegram, http: &HttpDelivery, chat: i64, document: &str, image: &str, target: BookingTarget,
        code: zeroize::Zeroizing<String>, handler: &BookingHandler, expires: Instant, cancellation: &Cancellation,
    ) -> Booked {
        let current = || cancellation.current() && Instant::now() < expires;
        let say = |text: String| { let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":text}), current); };
        say(tr("⌨️ Ввожу код и открываю день…", &self.language));
        let (handoff, unclicked) = mpsc::sync_channel(1);
        let (chosen, picked) = mpsc::sync_channel(1);
        let (result, response) = mpsc::sync_channel(1);
        let sent = current() && handler(BookingRequest {
            action: BookingAction::FillCaptcha { target: target.clone(), image: image.to_owned(), code, handoff, chosen },
            document: document.into(), expires: expires.min(Instant::now() + FILL_BUDGET), result,
        });
        if sent {
            match picked.recv_timeout(FILL_BUDGET + RESULT_GRACE) {
                Ok(Ok((Offer { date, time }, free))) => say(
                    tr("🔎 {day}: свободно {count} · 🖱 бронирую {time}…", &self.language)
                        .replace("{day}", &day_name(&date, &self.language))
                        .replace("{count}", &free.to_string()).replace("{time}", &time)),
                // The day pressed (the chosen one, or the one "any day" came to) had no free time left.
                Ok(Err(day)) => {
                    let _ = response.recv_timeout(RESULT_GRACE);
                    if !day.is_empty() {
                        say(tr("😕 {day}: свободных уже нет.", &self.language).replace("{day}", &day_name(&day, &self.language)));
                    }
                    return Booked::RanOut(day);
                }
                Err(_) => {}
            }
        }
        let applied = sent && response.recv_timeout(FILL_BUDGET + RESULT_GRACE).unwrap_or(false);
        Booked::Done(settle(telegram, http, chat, document, handler, image, &target, applied, &unclicked,
            &self.language, expires, cancellation.clone()))
    }
}

/// What became of a prompt that had to show a new choice.
#[derive(Debug, PartialEq, Eq)]
enum Refreshed {
    Edited,
    /// Sent again as this message: the old one must not take codes any more.
    Resent(i64),
    Lost,
}

/// A prompt shows the current choice or none at all: never old buttons or an old caption under a new choice.
fn refreshed(edit: impl FnOnce() -> bool, resend: impl FnOnce() -> Option<i64>) -> Refreshed {
    if edit() {
        return Refreshed::Edited;
    }
    resend().map_or(Refreshed::Lost, Refreshed::Resent)
}

enum Booked {
    /// The chosen day has no free time left (empty: no day of the table has any); the code stays typed.
    RanOut(String),
    /// The attempt ended; a new page to choose on, if any.
    Done(Option<(String, ceh_core::booking::PublicBookingDetails)>),
}

/// The CAPTCHA of a calendar page, read before any day is chosen.
pub(super) fn read_captcha(
    handler: &BookingHandler, document: &str, expires: Instant, current: impl Fn() -> bool,
) -> Option<String> {
    let (answer, image) = mpsc::sync_channel(1);
    let (unused, _) = mpsc::sync_channel(1);
    if !current() || !handler(BookingRequest {
        action: BookingAction::ReadCaptcha { target: BookingTarget::Day(None), response: answer },
        document: document.into(), expires: expires.min(Instant::now() + Duration::from_secs(3)), result: unused,
    }) {
        return None;
    }
    image.recv_timeout(Duration::from_secs(3)).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt() -> DayPrompt {
        DayPrompt::from_details(&json!({"office":"CNP Centro","offers":[
            {"date":"2026-12-15","time":"12:20"}, {"date":"2026-12-15","time":"12:25"},
            {"date":"2026-12-16","time":"13:05"},
        ]}), "test", "ru").unwrap()
    }

    #[test]
    fn the_code_comes_first_and_every_day_of_the_table_has_its_own_row() {
        let prompt = prompt();
        let caption = prompt.caption();
        assert!(caption.starts_with("✍️ Отправьте код с картинки"), "{caption}");
        assert!(caption.contains("📍 CNP Centro") && caption.contains("👤 test"));
        assert!(caption.ends_with("📅 День: любой или выберите конкретный"));
        let keyboard = prompt.keyboard();
        let rows: Vec<_> = keyboard["inline_keyboard"].as_array().unwrap().iter()
            .map(|row| row.as_array().unwrap().iter().map(|button| button["text"].as_str().unwrap()).collect::<Vec<_>>())
            .collect();
        assert_eq!(rows, [
            vec!["✅ 🎲 Любой день"],
            vec!["Вторник, 15 декабря  ·  свободно 2"],
            vec!["Среда, 16 декабря  ·  свободно 1"],
            vec!["✕ Отказаться от ситы"],
        ]);
    }

    #[test]
    fn a_day_that_ran_out_leaves_the_list_and_asks_for_another() {
        let mut prompt = prompt();
        prompt.press("2026-12-16").unwrap();
        assert_eq!(prompt.keyboard()["inline_keyboard"][2][0]["callback_data"].as_str().unwrap(), format!("{}2026-12-16", prompt.prefix));
        assert_eq!(prompt.target(), Some(BookingTarget::Day(Some("2026-12-16".into()))));
        assert!(prompt.keyboard()["inline_keyboard"][2][0]["text"].as_str().unwrap().starts_with("✅ Среда"));
        prompt.ran_out("2026-12-16");
        assert_eq!(prompt.target(), None);
        assert_eq!(prompt.days.len(), 1);
        assert!(prompt.caption().starts_with("⚠️ Среда, 16 декабря: свободных нет."));
        prompt.waiting = Some(zeroize::Zeroizing::new("ab12".into()));
        assert!(prompt.caption().contains("👇 Код получен."));
        prompt.press("any").unwrap();
        assert_eq!(prompt.target(), Some(BookingTarget::Day(None)));
        // A press from the old list names the day that ran out: it no longer chooses anything.
        assert!(prompt.press("2026-12-16").is_none());
        assert!(prompt.press("1").is_none());
        // No day of the table had a free time: none is left to offer.
        prompt.ran_out("");
        assert!(prompt.days.is_empty());
    }

    #[test]
    fn a_prompt_that_cannot_be_edited_is_sent_again_or_given_up() {
        assert_eq!(refreshed(|| true, || panic!("an edited prompt is not sent again")), Refreshed::Edited);
        assert_eq!(refreshed(|| false, || Some(42)), Refreshed::Resent(42));
        assert_eq!(refreshed(|| false, || None), Refreshed::Lost);
    }

    #[test]
    fn day_names_follow_the_language() {
        assert_eq!(day_name("2026-12-15", "en"), "Tuesday, December 15");
        assert_eq!(day_name("2026-12-15", "es"), "Martes, 15 de diciembre");
        assert_eq!(day_name("bad", "ru"), "bad");
    }
}
