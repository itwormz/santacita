//! Read-only appointment calendar in Telegram. Booking stays in the browser.
use super::{
    BookingAction, Cancellation, BookingHandler, BookingRequest, HttpDelivery, Telegram,
    telegram_updates::{Subscription, private_callback},
    tr,
};
use ceh_core::booking::{MAX_LIVE_OFFERS, normalize_booking_details};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const PAGE_SIZE: usize = 48;
const PREVIEW_SIZE: usize = 9;
const DAYS_PER_PAGE: usize = 3;

fn short_date(day: &str) -> String {
    format!("{}.{}", &day[8..], &day[5..7])
}

/// Why the times were taken off a calendar message: its time ran out, or the page with the choice is gone
/// (the site ended the session, the search moved on or was stopped).
fn closed_reason(timed_out: bool) -> &'static str {
    if timed_out {
        "Выбор закрыт: время на выбор вышло."
    } else {
        "Выбор закрыт: страница выбора ситы больше не открыта."
    }
}

pub(super) struct Calendar {
    days: Vec<(String, Vec<String>)>,
    prefix: String,
    language: String,
    office: Option<String>,
}

pub(super) fn calendar_days(details: &Value) -> Vec<(String, Vec<String>)> {
    let offers = details["offers"].as_array().into_iter().flatten();
    let mut days = BTreeMap::<String, Vec<String>>::new();
    for row in offers.take(MAX_LIVE_OFFERS) {
        for offer in normalize_booking_details(&json!({"offers":[row]})).offers {
            days.entry(offer.date).or_default().push(offer.time);
        }
    }
    days.into_iter()
        .take(32)
        .map(|(day, mut times)| {
            times.sort_unstable();
            times.dedup();
            (day, times)
        })
        .collect()
}

impl Calendar {
    pub(super) fn from_details(details: &Value, language: &str) -> Option<Self> {
        let days = calendar_days(details);
        (!days.is_empty()).then(|| Self {
            days,
            prefix: format!("cal:{}:", uuid::Uuid::new_v4().simple()),
            language: language.into(),
            office: normalize_booking_details(&json!({"office":details["office"]})).office,
        })
    }

    pub(super) fn summary(&self, profile: &str) -> String {
        format!("🗓 {}\n{profile}{}\n\n{}",
            tr("Открыт выбор ситы", &self.language),
            self.office_line(),
            tr("Доступное время", &self.language))
    }

    fn office_line(&self) -> String {
        self.office.as_ref().map_or_else(String::new, |office| format!("\n📍 {office}"))
    }

    fn button(&self, label: &str, action: &str) -> Value {
        json!({"text":label,"callback_data":format!("{}{action}", self.prefix)})
    }

    fn decline_button(&self) -> Vec<Value> {
        vec![self.button(
            &format!("✕ {}", tr("Отказаться от ситы", &self.language)),
            "decline",
        )]
    }

    pub(super) fn keyboard(&self) -> Value {
        if self.days.iter().map(|(_, times)| times.len()).sum::<usize>() > 3 {
            return self.summary_keyboard(0);
        }
        let mut rows = Vec::new();
        for (day_index, (day, times)) in self.days.iter().enumerate() {
            let date = short_date(day);
            for (index, time) in times.iter().enumerate() {
                rows.push(vec![self.button(
                    &format!("🕒 {date} · {time}"),
                    &format!("pick:{day_index}:{index}"),
                )]);
            }
        }
        rows.push(self.decline_button());
        json!({"inline_keyboard":rows})
    }

    fn summary_keyboard(&self, page: usize) -> Value {
        let pages = self.days.len().div_ceil(DAYS_PER_PAGE);
        let mut rows = Vec::new();
        for (day_index, (day, times)) in self
            .days
            .iter()
            .enumerate()
            .skip(page * DAYS_PER_PAGE)
            .take(DAYS_PER_PAGE)
        {
            let date = short_date(day);
            let heading = if times.len() > PREVIEW_SIZE {
                let extra = times.len() - PREVIEW_SIZE;
                let label = match (extra % 10, extra % 100) {
                    (1, n) if n != 11 => "ещё {count} вариант",
                    (2..=4, n) if !(12..=14).contains(&n) => "ещё {count} варианта",
                    _ => "ещё {count} вариантов",
                };
                format!("📅 {date} · {} ›", tr(label, &self.language).replace("{count}", &extra.to_string()))
            } else {
                format!("📅 {date}")
            };
            rows.push(vec![self.button(&heading, &format!("{day_index}:0"))]);
            let count = times.len().min(PREVIEW_SIZE);
            let buttons: Vec<_> = (0..count)
                .map(|i| {
                    let index = i * (times.len() - 1) / (count - 1).max(1);
                    self.button(&format!("🕒 {}", times[index]), &format!("pick:{day_index}:{index}"))
                })
                .collect();
            rows.extend(buttons.chunks(3).map(<[_]>::to_vec));
        }
        let mut nav = Vec::new();
        if page > 0 {
            nav.push(self.button("◀", &format!("days:{}", page - 1)));
        }
        if page + 1 < pages {
            nav.push(self.button("▶", &format!("days:{}", page + 1)));
        }
        if !nav.is_empty() {
            rows.push(nav);
        }
        rows.push(self.decline_button());
        json!({"inline_keyboard":rows})
    }

    fn offer_for_action(&self, action: &str) -> Option<ceh_core::booking::Offer> {
        let (day, index) = action.strip_prefix("pick:")?.split_once(':')?;
        let (date, times) = self.days.get(day.parse::<usize>().ok()?)?;
        let time = times.get(index.parse::<usize>().ok()?)?;
        Some(ceh_core::booking::Offer { date: date.clone(), time: time.clone() })
    }

    fn view(&self, action: &str, original: &str) -> Option<(String, Value)> {
        if action == "decline" {
            return Some((
                format!("⏳ {}", tr(
                    "Отказ принят. Проверяю, можно ли продолжить поиск…",
                    &self.language,
                )),
                json!({"inline_keyboard":[]}),
            ));
        }
        if action == "back" {
            return Some((original.to_owned(), self.keyboard()));
        }
        if let Some(page) = action.strip_prefix("days:") {
            let page: usize = page.parse().ok()?;
            if page < self.days.len().div_ceil(DAYS_PER_PAGE) {
                return Some((original.to_owned(), self.summary_keyboard(page)));
            }
            return None;
        }
        if let Some(offer) = self.offer_for_action(action) {
            let ceh_core::booking::Offer { date, time } = offer;
            let selected = tr("Отмечено в Telegram: {date} в {time}.", &self.language)
                .replace("{date}", &short_date(&date))
                .replace("{time}", &time);
            return Some((
                format!(
                    "🕒 {selected}{}\nℹ️ {}",
                    self.office_line(),
                    tr("Запись оформляется вручную.", &self.language)
                ),
                json!({"inline_keyboard":[[self.button(&format!("📅 {}", tr("Все даты", &self.language)), "back")], self.decline_button()]}),
            ));
        }
        let (day, page) = action.split_once(':')?;
        let (index, page): (usize, usize) = (day.parse().ok()?, page.parse().ok()?);
        let (day, times) = self.days.get(index)?;
        let pages = times.len().div_ceil(PAGE_SIZE);
        if page >= pages {
            return None;
        }
        let visible = times.chunks(PAGE_SIZE).nth(page)?;
        let mut keyboard: Vec<Vec<Value>> = visible
            .chunks(3)
            .enumerate()
            .map(|(row, times)| {
                times
                    .iter()
                    .enumerate()
                    .map(|(column, time)| {
                        let position = page * PAGE_SIZE + row * 3 + column;
                        self.button(&format!("🕒 {time}"), &format!("pick:{index}:{position}"))
                    })
                    .collect()
            })
            .collect();
        let mut navigation = Vec::new();
        if page > 0 {
            navigation.push(self.button("◀", &format!("{index}:{}", page - 1)));
        }
        if page + 1 < pages {
            navigation.push(self.button("▶", &format!("{index}:{}", page + 1)));
        }
        if !navigation.is_empty() {
            keyboard.push(navigation);
        }
        keyboard.push(vec![self.button(&format!("📅 {}", tr("Все даты", &self.language)), "back")]);
        keyboard.push(self.decline_button());
        let mut text = format!("📅 {}", short_date(day));
        if pages > 1 {
            text.push_str(&format!(" · {}/{}", page + 1, pages));
        }
        text.push_str(&self.office_line());
        Some((text, json!({"inline_keyboard":keyboard})))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn listen(
        self,
        telegram: Telegram,
        http: HttpDelivery,
        original: String,
        mut messages: BTreeMap<i64, (i64, Instant)>,
        cancellation: Cancellation,
        subscription: Subscription,
        booking: Option<(BookingHandler, String)>,
    ) {
        if messages.is_empty() {
            return;
        }
        // When a chosen time closed the choice for everyone: the booking that follows it is not the others' wait.
        let mut chosen_at = None;
        'offers: while cancellation.current() && messages.values().any(|(_, end)| Instant::now() < *end) {
            if let Ok(updates) = subscription.updates(&telegram, &http, || cancellation.current()) {
                for update in updates {
                    let Some((chat, message, callback, data)) = private_callback(&update) else {
                        continue;
                    };
                    let Some((expected, end)) = messages.get(&chat) else {
                        continue;
                    };
                    if *expected != message {
                        continue;
                    }
                    let current_message = || cancellation.current() && Instant::now() < *end;
                    let Some(action) = data.strip_prefix(&self.prefix) else {
                        continue;
                    };
                    if let Some((text, keyboard)) = self.view(action, &original) {
                        let _ = telegram.call(
                            &http,
                            "answerCallbackQuery",
                            json!({"callback_query_id":callback}),
                            current_message,
                        );
                        let mut selected = None;
                        let text = if let Some(offer) = self.offer_for_action(action) {
                            if !current_message() {
                                continue;
                            }
                            let (date, time) = (offer.date.clone(), offer.time.clone());
                            let applied = booking.as_ref().is_some_and(|(sender, document)| {
                                let (result, response) = std::sync::mpsc::sync_channel(1);
                                sender(BookingRequest {
                                    action: BookingAction::Select(offer.clone()),
                                    document: document.clone(),
                                    expires: (*end).min(Instant::now() + super::captcha_prompt::SELECT_BUDGET),
                                    result,
                                }) && response.recv_timeout(super::captcha_prompt::SELECT_BUDGET) == Ok(true)
                            });
                            let status = if applied {
                                selected = Some(offer);
                                "✅ Время выбрано."
                            } else {
                                "⚠️ Не удалось подтвердить выбор времени на странице."
                            };
                            format!("🕒 {} · {}{}\n{}", short_date(&date), time, self.office_line(), tr(status, &self.language))
                        } else {
                            text
                        };
                        let _ = telegram.call(&http, "editMessageText",
                            json!({"chat_id":chat,"message_id":message,"text":text,"reply_markup":if selected.is_some() { json!({"inline_keyboard":[]}) } else { keyboard }}), current_message);
                        if let Some(offer) = selected && let Some((handler, document)) = &booking {
                            chosen_at = Some(Instant::now());
                            if let Some((document, details)) = super::captcha_prompt::receive(
                                &telegram, &http, chat, document, handler, offer, &self.language, *end, cancellation.clone()
                            ) {
                                refreshed_offers(&telegram, &http, chat, &document, handler, details,
                                    &self.language, *end, cancellation.clone());
                            }
                            messages.remove(&chat);
                            break 'offers;
                        }
                        if action == "decline" && current_message() {
                            let end = *end;
                            let resumed = if let Some((sender, document)) = &booking {
                                let (result, response) = std::sync::mpsc::sync_channel(1);
                                sender(BookingRequest {
                                    action: BookingAction::Decline,
                                    document: document.clone(),
                                    expires: end,
                                    result,
                                }) && response.recv_timeout(Duration::from_secs(30)) == Ok(true)
                            } else {
                                false
                            };
                            let (icon, status) = if resumed {
                                ("🔎", "Сита отклонена. Поиск продолжен.")
                            } else {
                                ("⚠️", "Не удалось подтвердить возобновление поиска. Проверьте статус в /menu.")
                            };
                            let _ = telegram.call(&http, "editMessageText",
                                json!({"chat_id":chat,"message_id":message,"text":format!("{icon} {}", tr(status, &self.language)),"reply_markup":{"inline_keyboard":[]}}), || true);
                            messages.remove(&chat);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        // The times go with the buttons: the message says why, rather than ending in a heading with nothing below.
        let closed_at = chosen_at.unwrap_or_else(Instant::now);
        for (chat, (message, end)) in messages {
            let text = format!("{original}\n\n⌛ {}", tr(closed_reason(closed_at >= end), &self.language));
            let _ = telegram.call(
                &http,
                "editMessageText",
                json!({"chat_id":chat,"message_id":message,"text":text,"reply_markup":{"inline_keyboard":[]}}),
                || true,
            );
        }
    }

    pub(super) fn subscribe(
        &self,
        telegram: &Telegram,
    ) -> Result<Subscription, super::NotificationError> {
        let prefix = self.prefix.clone();
        Subscription::new(telegram, move |update| {
            private_callback(update).is_some_and(|(_, _, _, data)| data.starts_with(&prefix))
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn refreshed_offers(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, document: &str, handler: &BookingHandler,
    details: ceh_core::booking::PublicBookingDetails, language: &str, expires: Instant, cancellation: Cancellation,
) {
    let current = || cancellation.current() && Instant::now() < expires;
    let Ok(details) = serde_json::to_value(details) else { return };
    let Some(calendar) = Calendar::from_details(&details, language) else { return };
    let Ok(subscription) = calendar.subscribe(telegram) else { return };
    let text = format!("{}\n{}", tr("Прежнее время недоступно.", language), calendar.summary(""));
    let Ok(sent) = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":text,
        "reply_markup":calendar.keyboard()}), current) else { return };
    let Some(id) = sent["message_id"].as_i64() else { return };
    calendar.listen(telegram.clone(), http.clone(), text, [(chat, (id, expires))].into(),
        cancellation, subscription, Some((handler.clone(), document.into())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_choice_says_whether_its_time_ran_out_or_the_page_is_gone() {
        assert_eq!(tr(closed_reason(true), "en"), "Choice closed: the time to choose ran out.");
        assert_eq!(tr(closed_reason(false), "en"), "Choice closed: the appointment selection page is no longer open.");
    }

    #[test]
    fn short_list_combines_dates_and_times_in_direct_pick_buttons() {
        let calendar = Calendar::from_details(&json!({"offers":[
            {"date":"2027-01-25", "time":"09:30"},
            {"date":"2027-01-26", "time":"11:10"},
            {"date":"2027-01-26", "time":"13:40"}
        ]}), "en").unwrap();
        let keyboard = calendar.keyboard();
        let rows = keyboard["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.as_array().unwrap().len() == 1));
        assert_eq!(rows[0][0]["text"], "🕒 25.01 · 09:30");
        assert_eq!(rows[2][0]["text"], "🕒 26.01 · 13:40");
        let action = rows[2][0]["callback_data"].as_str().unwrap()
            .strip_prefix(&calendar.prefix).unwrap();
        assert!(calendar.view(action, "").unwrap().0.contains("26.01 at 13:40"));
        assert_eq!(calendar.view("back", "").unwrap().1, keyboard);
    }

    #[test]
    fn detail_pages_include_every_time_and_return_to_summary() {
        let offers = (0..38)
            .map(|step| {
                json!({"date":"2027-01-25", "time":format!(
                    "{:02}:{:02}", 15 + step / 12, (step % 12) * 5
                )})
            })
            .collect::<Vec<_>>();
        let calendar = Calendar::from_details(&json!({"offers":offers,"office":"CNP Centro"}), "en").unwrap();
        assert_eq!(
            calendar.keyboard()["inline_keyboard"][0][0]["text"],
            "📅 25.01 · 29 more options ›"
        );
        assert!(calendar.summary("test").contains("📍 CNP Centro"));
        assert!(calendar.view("pick:0:0", "").unwrap().0.contains("📍 CNP Centro"));
        assert!(calendar.view("0:0", "").unwrap().0.contains("📍 CNP Centro"));
        let mut rendered = Vec::new();
        for page in 0..38_usize.div_ceil(PAGE_SIZE) {
            let (_, markup) = calendar.view(&format!("0:{page}"), "summary").unwrap();
            rendered.extend(
                markup["inline_keyboard"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|row| row.as_array().unwrap())
                    .filter_map(|button| {
                        let data = button["callback_data"].as_str()?;
                        data.strip_prefix(&calendar.prefix)?
                            .starts_with("pick:")
                            .then(|| button["text"].as_str().unwrap().to_owned())
                    }),
            );
        }
        assert_eq!(rendered.len(), 38);
        let keyboard = calendar.keyboard();
        let rows = keyboard["inline_keyboard"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.as_array().unwrap().len())
                .collect::<Vec<_>>(),
            [1, 3, 3, 3, 1]
        );
        assert_eq!(rows[1][0]["text"], "🕒 15:00");
        assert_eq!(rows[3][2]["text"], "🕒 18:05");
        assert!(
            calendar
                .view("pick:0:37", "summary")
                .unwrap()
                .0
                .contains("Marked in Telegram: 25.01 at 18:05.")
        );
        assert_eq!(rendered.first().unwrap(), "🕒 15:00");
        assert_eq!(rendered.last().unwrap(), "🕒 18:05");
        assert!(calendar.view("0:1", "summary").is_none());
        assert_eq!(calendar.view("back", "summary").unwrap().0, "summary");
        let (declined, markup) = calendar.view("decline", "summary").unwrap();
        assert!(declined.contains("Selection declined"));
        assert_eq!(markup["inline_keyboard"], json!([]));
    }
}
