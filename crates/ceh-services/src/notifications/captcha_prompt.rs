//! Deliver a challenge only to the private chat that chose the slot.
use super::{Cancellation, BookingAction, BookingHandler, BookingRequest, HttpDelivery, NotificationError, NotificationRequest, Telegram, tr};
use super::telegram_updates::{Subscription, private_callback};
use base64::Engine;
use ceh_core::booking::{BookingRecoveryStatus, Offer, PublicBookingDetails};
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) fn receive(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, control_message: i64, document: &str,
    handler: &BookingHandler, offer: Offer, language: &str, expires: Instant, cancellation: Cancellation,
) -> Option<(String, PublicBookingDetails)> {
    let current = || cancellation.current() && Instant::now() < expires;
    let (answer, image) = mpsc::sync_channel(1);
    let (unused, _) = mpsc::sync_channel(1);
    if !current() || !handler(BookingRequest {
        action: BookingAction::ReadCaptcha { offer: offer.clone(), response: answer }, document: document.into(),
        expires: expires.min(Instant::now() + Duration::from_secs(3)), result: unused,
    }) {
        return None;
    }
    let Ok(Some(image)) = image.recv_timeout(Duration::from_secs(3)) else { return None };
    let decline = format!("captcha:decline:{}", uuid::Uuid::new_v4().simple());
    let decline_key = decline.clone();
    let Ok(subscription) = Subscription::new(telegram, move |update| {
        private_text(update, chat).is_some_and(|(_, code)| valid_code(code)) || private_callback(update)
            .is_some_and(|(sender, _, _, data)| sender == chat && data == decline_key)
    }) else { return None };
    let _ = telegram.call(http, "editMessageReplyMarkup", json!({
        "chat_id":chat, "message_id":control_message,
        "reply_markup":{"inline_keyboard":[[{
            "text":format!("✕ {}", tr("Отказаться от ситы", language)), "callback_data":decline
        }]]}
    }), &current);
    let caption = tr("🔐 Ответьте кодом с изображения, чтобы подтвердить запись.", language);
    let Ok(message) = send_photo(telegram, http, chat, &image, &caption, language, &current) else {
        clear_decline(telegram, http, chat, control_message);
        return None;
    };
    'prompt: while current() {
        let Ok(updates) = subscription.updates(telegram, http, &current) else {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        for update in updates {
            if let Some((sender, source, callback, data)) = private_callback(&update)
                && sender == chat && source == control_message && data == decline && current()
            {
                let _ = telegram.call(http, "answerCallbackQuery", json!({"callback_query_id":callback}), &current);
                let (result, response) = mpsc::sync_channel(1);
                let resumed = current() && handler(BookingRequest {
                    action: BookingAction::Decline, document: document.into(), expires, result,
                }) && response.recv_timeout(Duration::from_secs(30)) == Ok(true);
                let status = if resumed { "Сита отклонена. Поиск продолжен." }
                    else { "Не удалось подтвердить возобновление поиска. Проверьте статус в /menu." };
                let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":tr(status, language)}), || true);
                break 'prompt;
            }
            let Some((reply, code)) = private_text(&update, chat) else { continue };
            if !valid_code(code) {
                continue;
            }
            if reply != Some(message) {
                let _ = telegram.call(http, "sendMessage", json!({
                    "chat_id":chat, "text":tr("Ответьте на последнее сообщение с изображением CAPTCHA.", language)
                }), &current);
                continue;
            }
            clear_decline(telegram, http, chat, control_message);
            let applied = dispatch(handler, BookingAction::FillCaptcha {
                offer: offer.clone(), image: image.clone(), code: zeroize::Zeroizing::new(code.to_owned())
            }, document, expires, Duration::from_secs(45), &current);
            if applied && ceh_core::booking::FINAL_CLICK_WITHHELD {
                // A test build stopped before “Confirmar”: the page is filled and ticked, nothing is booked.
                let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                    "text":tr("🧪 Тестовая сборка: всё заполнено и отмечено, «Confirmar» не нажата. Сита не оформлена.", language)}), &current);
                return None;
            }
            let limit = expires.min(Instant::now() + Duration::from_secs(if applied { 25 } else { 6 }));
            while current() && Instant::now() < limit {
                if let Some(number) = read_browser(handler, BookingAction::ReadConfirmation, document, limit, &current) {
                    let text = format!("{}\n{}: {number}", tr("✅ Сита подтверждена", language), tr("Номер записи", language));
                    let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,"text":text,"protect_content":true}), &current);
                    return None;
                }
                if let Some(page) = read_browser(handler, BookingAction::ReadRecovery, document, limit, &current) {
                    match page.status {
                        BookingRecoveryStatus::Blocked => {
                            let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                                "text":tr("⚠️ ICP отклонил запрос. Попытка остановлена.", language)}), &current);
                            return None;
                        }
                        BookingRecoveryStatus::CaptchaRefreshed { details, image: refreshed, rejected }
                            if refreshed != image && (rejected || page.document != document) => {
                            let status = if rejected { "⚠️ Код с изображения не подошёл." }
                                else { "🔄 Страница обновила код с изображения." };
                            let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                                "text":tr(status, language)}), &current);
                            if details.offers.contains(&offer)
                                && dispatch(handler, BookingAction::Select(offer.clone()), &page.document, expires, Duration::from_secs(3), &current)
                            {
                                return receive(telegram, http, chat, control_message, &page.document, handler, offer, language, expires, cancellation);
                            }
                            if !details.offers.is_empty() {
                                return Some((page.document, details));
                            }
                            restart_button(telegram, http, chat, &page.document, handler, language, expires, &current);
                            return None;
                        }
                        BookingRecoveryStatus::Unavailable => {
                            let resumed = dispatch(handler, BookingAction::Restart, &page.document, expires, Duration::from_secs(15), &current);
                            if resumed {
                                let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                                    "text":tr("⚠️ Не удалось подтвердить запись. Поиск продолжается.", language)}), &current);
                            } else {
                                restart_button(telegram, http, chat, &page.document, handler, language, expires, &current);
                            }
                            return None;
                        }
                        BookingRecoveryStatus::Expired => {
                            restart_button(telegram, http, chat, &page.document, handler, language, expires, &current);
                            return None;
                        }
                        _ => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(750));
            }
            let _ = telegram.call(http, "sendMessage", json!({"chat_id":chat,
                "text":tr("⚠️ Не удалось подтвердить запись. Проверьте текущую страницу.", language)}), &current);
            return None;
        }
    }
    clear_decline(telegram, http, chat, control_message);
    None
}

fn dispatch(
    handler: &BookingHandler, action: BookingAction, document: &str, expires: Instant,
    timeout: Duration, current: impl Fn() -> bool,
) -> bool {
    let (result, response) = mpsc::sync_channel(1);
    current() && handler(BookingRequest {
        action, document: document.into(), expires: expires.min(Instant::now() + timeout), result,
    }) && response.recv_timeout(timeout).unwrap_or(false)
}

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

fn restart_button(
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

fn clear_decline(telegram: &Telegram, http: &HttpDelivery, chat: i64, message: i64) {
    let _ = telegram.call(http, "editMessageReplyMarkup", json!({
        "chat_id":chat,"message_id":message,"reply_markup":{"inline_keyboard":[]}
    }), || true);
}

fn valid_code(code: &str) -> bool {
    (1..=16).contains(&code.len()) && code.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn private_text(update: &Value, chat: i64) -> Option<(Option<i64>, &str)> {
    let message = &update["message"];
    if message["chat"]["id"].as_i64() != Some(chat) || message["chat"]["type"] != "private"
        || message["from"]["id"].as_i64() != Some(chat)
    {
        return None;
    }
    Some((message["reply_to_message"]["message_id"].as_i64(), message["text"].as_str()?.trim()))
}

fn send_photo(
    telegram: &Telegram, http: &HttpDelivery, chat: i64, image: &str, caption: &str, language: &str,
    current: impl Fn() -> bool,
) -> Result<i64, NotificationError> {
    let encoded = image.strip_prefix("data:image/png;base64,").filter(|s| s.len() <= 128 * 1024)
        .ok_or(NotificationError::InvalidResponse)?;
    let png = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| NotificationError::InvalidResponse)?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(NotificationError::InvalidResponse);
    }
    let boundary = uuid::Uuid::new_v4().simple().to_string();
    let mut body = Vec::new();
    let reply_markup = json!({
        "force_reply":true, "input_field_placeholder":tr("Код с изображения", language)
    }).to_string();
    for (name, value) in [("chat_id", chat.to_string()), ("caption", caption.to_owned()), ("protect_content", "true".into()), ("reply_markup", reply_markup)] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"captcha.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
    body.extend_from_slice(&png);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let request = NotificationRequest {
        url: format!("{}/bot{}/sendPhoto", telegram.api_base, *telegram.token),
        method: "POST",
        headers: vec![("Content-Type".into(), format!("multipart/form-data; boundary={boundary}"))],
        body: Some(body),
    };
    let result: Value = serde_json::from_slice(http.send(&request, 1, current)?.body())
        .map_err(|_| NotificationError::InvalidResponse)?;
    if result["ok"] != true {
        return Err(NotificationError::InvalidResponse);
    }
    result["result"]["message_id"].as_i64().ok_or(NotificationError::InvalidResponse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_must_come_from_the_selected_private_chat() {
        let reply = |sender, kind, message| json!({"message":{
            "chat":{"id":12,"type":kind}, "from":{"id":sender},
            "reply_to_message":{"message_id":message}, "text":" X1 "
        }});
        assert_eq!(private_text(&reply(12, "private", 42), 12), Some((Some(42), "X1")));
        assert!(private_text(&reply(33, "private", 42), 12).is_none());
        assert!(private_text(&reply(12, "group", 42), 12).is_none());
        assert!(private_text(&reply(12, "private", 42), 13).is_none());
        let unthreaded = json!({"message":{"chat":{"id":12,"type":"private"},"from":{"id":12},"text":"X1"}});
        assert_eq!(private_text(&unthreaded, 12), Some((None, "X1")));
        assert!(!valid_code("/menu"));
    }
}
