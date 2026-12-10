//! Deliver a challenge only to the private chat that chose the slot.
use super::{Cancellation, BookingAction, BookingHandler, BookingRequest, HttpDelivery, NotificationError, Telegram, tr};
use super::telegram_updates::{Subscription, private_callback};
use base64::Engine;
use ceh_core::booking::{BookingRecoveryStatus, BookingTarget, Offer, PublicBookingDetails};
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[allow(clippy::too_many_arguments)]
pub(super) fn receive(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, document: &str,
    handler: &BookingHandler, offer: Offer, language: &str, expires: Instant, cancellation: Cancellation,
) -> Option<(String, PublicBookingDetails)> {
    let current = || cancellation.current() && Instant::now() < expires;
    let (answer, image) = mpsc::sync_channel(1);
    let (unused, _) = mpsc::sync_channel(1);
    if !current() || !handler(BookingRequest {
        action: BookingAction::ReadCaptcha { target: BookingTarget::Slot(offer.clone()), response: answer }, document: document.into(),
        expires: expires.min(Instant::now() + Duration::from_secs(3)), result: unused,
    }) {
        return None;
    }
    let Ok(Some(image)) = image.recv_timeout(Duration::from_secs(3)) else { return None };
    let decline = format!("captcha:decline:{}", uuid::Uuid::new_v4().simple());
    let decline_key = decline.clone();
    let Ok(subscription) = Subscription::new(telegram, move |update| {
        private_text(update, chat).is_some_and(|(_, _, code)| valid_code(code)) || private_callback(update)
            .is_some_and(|(sender, _, _, data)| sender == chat && data == decline_key)
    }) else { return None };
    // The way out stays under the CAPTCHA itself, the last message the person sees.
    let keyboard = json!({"inline_keyboard":[[{
        "text":format!("✕ {}", tr("Отказаться от ситы", language)), "callback_data":decline
    }]]});
    let caption = tr("🔐 Ответьте кодом с изображения, чтобы подтвердить запись.", language);
    let Ok(message) = send_photo(telegram, http, chat, &image, &caption, &keyboard, current) else {
        return None;
    };
    'prompt: while current() {
        let Ok(updates) = subscription.updates(telegram, http, current) else {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        for update in updates {
            if let Some((sender, source, callback, data)) = private_callback(&update)
                && sender == chat && source == message && data == decline && current()
            {
                let _ = telegram.call(http, "answerCallbackQuery", json!({"callback_query_id":callback}), current);
                let (result, response) = mpsc::sync_channel(1);
                let resumed = current() && handler(BookingRequest {
                    action: BookingAction::Decline, document: document.into(), expires, result,
                }) && response.recv_timeout(Duration::from_secs(30)) == Ok(true);
                let status = if resumed { "Сита отклонена. Поиск продолжен." }
                    else { "Не удалось подтвердить возобновление поиска. Проверьте статус в /menu." };
                let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":tr(status, language)}), || true);
                break 'prompt;
            }
            let Some((reply, id, code)) = private_text(&update, chat) else { continue };
            if !valid_code(code) {
                continue;
            }
            // A code sent after this image answers it, a reply to it too; a reply to an older image does not.
            if reply.map_or(id <= Some(message), |reply| reply != message) {
                let _ = telegram.call(http, "sendMessage", json!({
                    "chat_id":chat, "text":tr("Ответьте на последнее сообщение с изображением CAPTCHA.", language)
                }), current);
                continue;
            }
            clear_decline(telegram, http, chat, message);
            let (handoff, unclicked) = mpsc::sync_channel(1);
            let (chosen, _) = mpsc::sync_channel(1);
            let applied = dispatch(handler, BookingAction::FillCaptcha {
                target: BookingTarget::Slot(offer.clone()), image: image.clone(),
                code: zeroize::Zeroizing::new(code.to_owned()), handoff, chosen,
            }, document, expires, Duration::from_secs(45), current);
            return settle(telegram, http, chat, document, handler, &image, &BookingTarget::Slot(offer.clone()),
                applied, &unclicked, language, expires, cancellation);
        }
    }
    clear_decline(telegram, http, chat, message);
    None
}

/// What follows a typed code: the appointment number, a refused code or a changed page. Returns the new page's
/// document and free times when the person should choose again there.
#[allow(clippy::too_many_arguments)]
pub(super) fn settle(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, document: &str, handler: &BookingHandler, image: &str,
    target: &BookingTarget, applied: bool, unclicked: &mpsc::Receiver<&'static str>, language: &str, expires: Instant,
    cancellation: Cancellation,
) -> Option<(String, PublicBookingDetails)> {
    let current = || cancellation.current() && Instant::now() < expires;
    if !applied && let Ok(button) = unclicked.try_recv() {
        // The page is the person's now: the app says what is left and reads nothing more from it.
        let text = if button == "review" {
            tr("✋ Код введён, но приложение не смогло отметить подтверждение. Отметьте галочки и нажмите «Confirmar» в браузере сами.", language)
        } else {
            tr("✋ Код введён, но приложение не смогло нажать «{button}». Закончите запись в браузере сами.", language)
                .replace("{button}", button)
        };
        let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":text}), || true);
        return None;
    }
    if applied && ceh_core::booking::FINAL_CLICK_WITHHELD {
        // A test build stopped before “Confirmar”: the page is filled and ticked, nothing is booked.
        let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
            "text":tr("🧪 Тестовая сборка: всё заполнено и отмечено, «Confirmar» не нажата. Сита не оформлена.", language)}), current);
        return None;
    }
    // A refused code leaves time to read the reloaded page: the app may save it for diagnostics first.
    let limit = expires.min(Instant::now() + Duration::from_secs(if applied { 25 } else { 15 }));
    while current() && Instant::now() < limit {
        if let Some(number) = read_browser(handler, BookingAction::ReadConfirmation, document, limit, current) {
            let text = format!("{}\n{}: {number}", tr("✅ Сита подтверждена", language), tr("Номер записи", language));
            // The appointment is booked: the number must arrive even through a brief network failure, and
            // a stop of the search no longer matters for it. A repeated message is harmless; a lost one is not.
            for pause in [0, 2, 5, 15, 30] {
                std::thread::sleep(Duration::from_secs(pause));
                if telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":text,"protect_content":true}), || true).is_ok() {
                    break;
                }
            }
            return None;
        }
        if let Some(page) = read_browser(handler, BookingAction::ReadRecovery, document, limit, current) {
            match page.status {
                BookingRecoveryStatus::Blocked => {
                    let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                        "text":tr("⚠️ ICP отклонил запрос. Попытка остановлена.", language)}), current);
                    return None;
                }
                BookingRecoveryStatus::CaptchaRefreshed { details, image: refreshed, rejected }
                    if refreshed != image && (rejected || page.document != document) => {
                    let status = if rejected { "⚠️ Код с изображения не подошёл." }
                        else { "🔄 Страница обновила код с изображения." };
                    let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                        "text":tr(status, language)}), current);
                    if let BookingTarget::Slot(offer) = target
                        && details.offers.contains(offer)
                        && dispatch(handler, BookingAction::Select(offer.clone()), &page.document, expires, SELECT_BUDGET, current)
                    {
                        return receive(telegram, http, chat, &page.document, handler, offer.clone(), language, expires, cancellation);
                    }
                    if !details.offers.is_empty() {
                        return Some((page.document, details));
                    }
                    restart_button(telegram, http, chat, &page.document, handler, language, expires, current);
                    return None;
                }
                // After “Confirmar” the page is left as it is for the person: a restart is only offered.
                BookingRecoveryStatus::Unavailable if applied => {
                    restart_button(telegram, http, chat, &page.document, handler, language, expires, current);
                    return None;
                }
                BookingRecoveryStatus::Unavailable => {
                    let resumed = dispatch(handler, BookingAction::Restart, &page.document, expires, Duration::from_secs(15), current);
                    if resumed {
                        let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                            "text":tr("⚠️ Не удалось подтвердить запись. Поиск продолжается.", language)}), current);
                    } else {
                        restart_button(telegram, http, chat, &page.document, handler, language, expires, current);
                    }
                    return None;
                }
                BookingRecoveryStatus::Expired => {
                    restart_button(telegram, http, chat, &page.document, handler, language, expires, current);
                    return None;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(750));
    }
    let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
        "text":tr("⚠️ Не удалось подтвердить запись. Проверьте текущую страницу.", language)}), current);
    None
}

/// How long a time chosen in Telegram may take on the page: the profile's reading pause, the cursor's path and the check.
pub(super) const SELECT_BUDGET: Duration = Duration::from_secs(12);
fn dispatch(
    handler: &BookingHandler, action: BookingAction, document: &str, expires: Instant,
    timeout: Duration, current: impl Fn() -> bool,
) -> bool {
    let (result, response) = mpsc::sync_channel(1);
    // The browser works until `expires` and may finish its last read just after it: the answer is awaited a little
    // longer, so an outcome sent at the deadline (such as a button left to the person) still arrives.
    current() && handler(BookingRequest {
        action, document: document.into(), expires: expires.min(Instant::now() + timeout), result,
    }) && response.recv_timeout(timeout + RESULT_GRACE).unwrap_or(false)
}
/// Covers the worker's last poll (150 ms) and its last browser call (up to 2 s) after its deadline.
pub(super) const RESULT_GRACE: Duration = Duration::from_secs(3);

fn read_browser<T>(
    handler: &BookingHandler, action: impl FnOnce(mpsc::SyncSender<Option<T>>) -> BookingAction,
    document: &str, expires: Instant, current: impl Fn() -> bool,
) -> Option<T> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (result, _) = mpsc::sync_channel(1);
    if !current() || !handler(BookingRequest {
        action: action(sender), document: document.into(),
        expires: expires.min(Instant::now() + Duration::from_secs(2)), result,
    }) {
        return None;
    }
    receiver.recv_timeout(Duration::from_secs(2)).ok().flatten()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn restart_button(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, document: &str,
    handler: &BookingHandler, language: &str, expires: Instant, current: impl Fn() -> bool,
) {
    let key = format!("captcha:restart:{}", uuid::Uuid::new_v4().simple());
    let filter = key.clone();
    let Ok(subscription) = Subscription::new(telegram, move |update| private_callback(update)
        .is_some_and(|(sender, _, _, data)| sender == chat && data == filter)) else { return };
    let Ok(sent) = telegram.call(http,"sendMessage",json!({"chat_id":chat,
        "text":tr("⚠️ Страница выбора ситы изменилась.", language),
        "reply_markup":{"inline_keyboard":[[{"text":tr("↩ Продолжить поиск с начала", language),"callback_data":key}]]}
    }), &current) else { return };
    let Some(id) = sent["message_id"].as_i64() else { return };
    'wait: while current() {
        if let Ok(updates) = subscription.updates(telegram, http, &current) {
            for update in updates {
                let Some((sender, source, callback, data)) = private_callback(&update) else { continue };
                if sender != chat || source != id || data != key || !current() { continue; }
                let _ = telegram.call(http, "answerCallbackQuery", json!({"callback_query_id":callback}), &current);
                let resumed = dispatch(handler, BookingAction::Restart, document, expires, Duration::from_secs(15), &current);
                let status = if resumed { "⚠️ Не удалось подтвердить запись. Поиск продолжается." }
                    else { "Не удалось подтвердить возобновление поиска. Проверьте статус в /menu." };
                let _ = telegram.call(http,"editMessageText",json!({"chat_id":chat,"message_id":id,
                    "text":tr(status, language),"reply_markup":{"inline_keyboard":[]}}), || true);
                break 'wait;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    clear_decline(telegram, http, chat, id);
}

pub(super) fn clear_decline(telegram: &Telegram, http: &HttpDelivery, chat: i64, message: i64) {
    let _ = telegram.call(http, "editMessageReplyMarkup", json!({
        "chat_id":chat,"message_id":message,"reply_markup":{"inline_keyboard":[]}
    }), || true);
}

pub(super) fn valid_code(code: &str) -> bool {
    (1..=16).contains(&code.len()) && code.bytes().all(|c| c.is_ascii_alphanumeric())
}

/// The message a private text replies to, its own id and its text.
pub(super) fn private_text(update: &Value, chat: i64) -> Option<(Option<i64>, Option<i64>, &str)> {
    let message = &update["message"];
    if message["chat"]["id"].as_i64() != Some(chat) || message["chat"]["type"] != "private"
        || message["from"]["id"].as_i64() != Some(chat)
    {
        return None;
    }
    Some((message["reply_to_message"]["message_id"].as_i64(), message["message_id"].as_i64(), message["text"].as_str()?.trim()))
}

pub(super) fn send_photo(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, image: &str, caption: &str, keyboard: &Value,
    current: impl Fn() -> bool,
) -> Result<i64, NotificationError> {
    let encoded = image.strip_prefix("data:image/png;base64,").filter(|s| s.len() <= 128 * 1024)
        .ok_or(NotificationError::InvalidResponse)?;
    let png = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| NotificationError::InvalidResponse)?;
    let fields = [("chat_id", chat.to_string()), ("caption", caption.to_owned()), ("protect_content", "true".into()),
        ("reply_markup", keyboard.to_string())];
    telegram.send_photo(http, &fields, &png, current)?["message_id"].as_i64().ok_or(NotificationError::InvalidResponse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_must_come_from_the_selected_private_chat() {
        let reply = |sender, kind, message| json!({"message":{
            "chat":{"id":12,"type":kind}, "from":{"id":sender}, "message_id":50,
            "reply_to_message":{"message_id":message}, "text":" X1 "
        }});
        assert_eq!(private_text(&reply(12, "private", 42), 12), Some((Some(42), Some(50), "X1")));
        assert!(private_text(&reply(33, "private", 42), 12).is_none());
        assert!(private_text(&reply(12, "group", 42), 12).is_none());
        assert!(private_text(&reply(12, "private", 42), 13).is_none());
        let unthreaded = json!({"message":{"chat":{"id":12,"type":"private"},"from":{"id":12},"message_id":51,"text":"X1"}});
        assert_eq!(private_text(&unthreaded, 12), Some((None, Some(51), "X1")));
        assert!(!valid_code("/menu"));
    }
}
