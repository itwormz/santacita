//! Office keyboards and a short-lived ballot over one bot's update stream.
use super::telegram_updates::{Subscription, button_deadline, private_callback};
use super::{HttpDelivery, NotificationError, PreparedNotifications, Telegram, settings, text, tr};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq, Eq)]
enum Vote {
    Expired,
    Selected(usize),
    AlreadySelected,
}

struct OfficeBallot<'a> {
    prefix: String,
    labels: &'a [String],
    messages: BTreeMap<i64, (i64, Instant)>,
    decided: bool,
}
impl<'a> OfficeBallot<'a> {
    fn new(nonce: &str, labels: &'a [String]) -> Option<Self> {
        if !(2..=128).contains(&labels.len())
            || labels.iter().any(|label| label.trim().is_empty())
            || labels.iter().collect::<HashSet<_>>().len() != labels.len()
        {
            return None;
        }
        Some(Self {
            prefix: format!("office:{nonce}:"),
            labels,
            messages: BTreeMap::new(),
            decided: false,
        })
    }

    fn register(&mut self, chat: i64, message: i64) {
        self.messages.insert(chat, (message, button_deadline()));
    }

    fn keyboard(&self) -> Value {
        let rows: Vec<_> = self.labels.iter().enumerate().map(|(index, label)| {
            json!([{"text":format!("📍 {label}"),"callback_data":format!("{}{index}", self.prefix)}])
        }).collect();
        json!({"inline_keyboard":rows})
    }

    fn collecting(&self) -> bool {
        !self.decided && self.messages.values().any(|(_, deadline)| Instant::now() < *deadline)
    }

    fn finish(&self, telegram: &Telegram, http: &HttpDelivery, summary: &str) {
        for (chat, (message, _)) in &self.messages {
            let edit = telegram.call(
                http,
                "editMessageText",
                json!({"chat_id":chat,"message_id":message,"text":summary,
                       "reply_markup":{"inline_keyboard":[]}}),
                || true,
            );
            if edit.is_err() {
                let _ = telegram.call(
                    http,
                    "editMessageReplyMarkup",
                    json!({"chat_id":chat,"message_id":message,"reply_markup":{"inline_keyboard":[]}}),
                    || true,
                );
            }
        }
    }

    fn vote<'b>(&mut self, update: &'b Value) -> Option<(&'b str, Vote)> {
        let (chat, message, callback, data) = private_callback(update)?;
        let (expected, deadline) = self.messages.get(&chat)?;
        if *expected != message {
            return None;
        }
        if Instant::now() >= *deadline {
            return Some((callback, Vote::Expired));
        }
        let index = data.strip_prefix(&self.prefix)
            .and_then(|index| index.parse::<usize>().ok())
            .filter(|&index| index < self.labels.len());
        let Some(index) = index else {
            return Some((callback, Vote::Expired));
        };
        if self.decided {
            return Some((callback, Vote::AlreadySelected));
        }
        self.decided = true;
        Some((callback, Vote::Selected(index)))
    }
}

pub struct OfficeChannel {
    telegram: Telegram,
    recipients: Vec<i64>,
}
impl OfficeChannel {
    pub fn from_prepared(prepared: &PreparedNotifications, raw_config: &Value) -> Option<Self> {
        let config = settings(raw_config);
        let channel = &config["telegram"];
        if channel["enabled"] != true
            || !channel["events"]
                .as_array()?
                .iter()
                .any(|event| event == "office")
        {
            return None;
        }
        let recipients: Vec<_> = channel["recipients"]
            .as_array()?
            .iter()
            .filter(|recipient| recipient["type"] == "private")
            .filter_map(|recipient| recipient["id"].as_str()?.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if recipients.is_empty() {
            return None;
        }
        let secret = prepared.secrets.get(text(channel, "secret_ref", ""))?;
        let telegram = Telegram::new(text(secret.value(), "token", "")).ok()?;
        Some(Self {
            telegram,
            recipients,
        })
    }

    /// Run off the browser thread. The receiver takes at most one result for this offer.
    pub fn offer(
        &self,
        http: &HttpDelivery,
        labels: &[String],
        profile: &str,
        language: &str,
        current: impl Fn() -> bool,
        publish: impl Fn(usize) -> bool,
    ) {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let Some(mut ballot) = OfficeBallot::new(&nonce, labels) else {
            return;
        };
        let prefix = ballot.prefix.clone();
        let recipients = self.recipients.clone();
        let Ok(subscription) = Subscription::new(&self.telegram, move |update| {
            private_callback(update).is_some_and(|(chat, _, _, data)| {
                recipients.contains(&chat) && data.starts_with(&prefix)
            })
        }) else { return };
        if !matches!(
            self.telegram.call(http, "getWebhookInfo", json!({}), &current),
            Ok(info) if info["url"].as_str() == Some("")
        ) {
            return;
        }
        let message = format!(
            "🏢 {}\n\n👤 {}",
            tr("Выберите офис для продолжения поиска.", language),
            profile
        );
        let keyboard = ballot.keyboard();
        for chat in &self.recipients {
            if !current() {
                break;
            }
            let data = json!({"chat_id":chat,"text":message,"reply_markup":keyboard});
            if let Ok(sent) = self.telegram.call(http, "sendMessage", data, &current)
                && let Some(message) = sent["message_id"].as_i64()
            {
                ballot.register(*chat, message);
            }
        }
        let selected = self.receive(http, &subscription, &mut ballot, language, current, publish);
        let status = match selected {
            Some(index) => format!("✅ {}\n📍 {}", tr("Принят выбор офиса:", language), labels[index],),
            None => format!("⌛ {}", tr("Выбор офиса устарел.", language)),
        };
        ballot.finish(&self.telegram, http, &format!("{status}\n\n👤 {profile}"));
    }

    fn receive(
        &self,
        http: &HttpDelivery,
        subscription: &Subscription,
        ballot: &mut OfficeBallot<'_>,
        language: &str,
        current: impl Fn() -> bool,
        publish: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let mut selected = None;
        while current() && ballot.collecting() {
            let updates = match subscription.updates(&self.telegram, http, &current) {
                Ok(updates) => updates,
                Err(NotificationError::Busy | NotificationError::Network | NotificationError::Http(409 | 429 | 500..=599)) => {
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                _ => break,
            };
            for update in updates {
                if let Some((id, vote)) = ballot.vote(&update) {
                    let message = match vote {
                        Vote::Selected(index) if current() && publish(index) => {
                            selected = Some(index);
                            "Ответ получен. Проверяю офис."
                        }
                        Vote::AlreadySelected => "Ответ на этот выбор уже получен.",
                        _ => "Выбор офиса устарел.",
                    };
                    let _ = self.telegram.call(
                        http,
                        "answerCallbackQuery",
                        json!({
                            "callback_query_id":id,"text":tr(message, language)
                        }),
                        || true,
                    );
                }
            }
            // Respect the same minimum interval if Telegram returned before the long poll elapsed.
            if ballot.collecting() {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn callback(update: i64, chat: i64, user: i64, message: i64, data: &str) -> Value {
        json!({"update_id":update,"callback_query":{
            "id":format!("callback-{update}"),"from":{"id":user},
            "message":{"message_id":message,"chat":{"id":chat,"type":"private"}},"data":data
        }})
    }

    #[test]
    fn first_valid_update_wins_even_with_invalid_and_unsorted_callbacks() {
        let choice = uuid::Uuid::new_v4().simple().to_string();
        let labels = ["Uno".into(), "Dos".into()];
        let mut ballot = OfficeBallot::new(&choice, &labels).unwrap();
        ballot.register(10, 100);
        ballot.register(20, 200);
        let mut updates = [
            callback(8, 10, 10, 100, &format!("office:{choice}:0")),
            callback(3, 10, 20, 100, &format!("office:{choice}:0")),
            callback(4, 20, 20, 999, &format!("office:{choice}:0")),
            callback(5, 10, 10, 100, "office:old:0"),
            callback(6, 20, 20, 200, &format!("office:{choice}:9")),
            callback(7, 20, 20, 200, &format!("office:{choice}:1")),
        ];
        updates.sort_by_key(|update| update["update_id"].as_i64());
        let decisions: Vec<_> = updates
            .iter()
            .filter_map(|update| ballot.vote(update))
            .map(|(_, decision)| decision)
            .collect();
        assert_eq!(
            decisions,
            [
                Vote::Expired,
                Vote::Expired,
                Vote::Selected(1),
                Vote::AlreadySelected
            ]
        );
    }

    #[test]
    fn two_private_chats_receive_keyboards_but_only_the_first_vote_is_delivered() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut replies = Vec::new();
            let mut data = String::new();
            let end = Instant::now() + Duration::from_secs(5);
            for expected in [
                "getWebhookInfo",
                "sendMessage",
                "sendMessage",
                "getUpdates",
                "answerCallbackQuery",
                "answerCallbackQuery",
                "editMessageText",
                "editMessageText",
            ] {
                // Under load a connection can arrive empty or close before its request line: skip it and
                // wait for the real request until the deadline, instead of failing on a half-read line.
                let (mut reader, mut line) = loop {
                    let stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(err)
                            if err.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < end =>
                        {
                            std::thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        Err(err) => panic!("missing local request {expected}: {err}"),
                    };
                    // An accepted socket may inherit the listener's non-blocking mode on BSD/macOS.
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    let complete = reader.read_line(&mut line).is_ok_and(|read| read > 0)
                        && line.split_whitespace().nth(1).is_some();
                    if complete {
                        break (reader, line);
                    }
                    assert!(Instant::now() < end, "missing local request {expected}: incomplete request line");
                };
                let path = line.split_whitespace().nth(1).unwrap().to_owned();
                assert!(path.ends_with(expected), "{path}");
                let mut length = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((key, value)) = line.split_once(':')
                        && key.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let result = match expected {
                    "getWebhookInfo" => json!({"url":""}),
                    "sendMessage" => {
                        let buttons = body["reply_markup"]["inline_keyboard"].as_array().unwrap();
                        assert_eq!(buttons.len(), 2);
                        assert_eq!(buttons[1][0]["text"], "📍 Dos");
                        assert!(body["text"].as_str().unwrap().starts_with("🏢 "));
                        data = buttons[1][0]["callback_data"].as_str().unwrap().to_owned();
                        json!({"message_id": body["chat_id"].as_i64().unwrap() * 10})
                    }
                    "getUpdates" => json!([
                        callback(20, 10, 10, 100, &data),
                        callback(10, 20, 20, 200, &data),
                    ]),
                    "answerCallbackQuery" => {
                        replies.push(body["text"].as_str().unwrap().to_owned());
                        json!(true)
                    }
                    _ => {
                        assert_eq!(body["reply_markup"]["inline_keyboard"], json!([]));
                        assert_eq!(body["text"], "✅ Office choice accepted:\n📍 Dos\n\n👤 test");
                        json!(true)
                    }
                };
                let response = json!({"ok":true,"result":result}).to_string();
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
            }
            replies
        });
        let mut telegram = Telegram::new("712345:synthetic").unwrap();
        telegram.api_base = base;
        let channel = OfficeChannel {
            telegram,
            recipients: vec![10, 20],
        };
        let delivery = HttpDelivery::configured(false).unwrap();
        let choice = std::cell::Cell::new(None);
        channel.offer(
            &delivery,
            &["Uno".into(), "Dos".into()],
            "test",
            "en",
            || true,
            |index| {
                assert_eq!(choice.replace(Some(index)), None);
                true
            },
        );
        assert_eq!(choice.get(), Some(1));
        assert_eq!(
            server.join().unwrap(),
            [
                "Reply received. Checking the office.",
                "A reply has already been received for this choice.",
            ]
        );
    }

    #[test]
    fn ambiguous_labels_cannot_be_offered() {
        assert!(OfficeBallot::new(&uuid::Uuid::new_v4().simple().to_string(), &["Uno".into(), "Uno".into()]).is_none());
    }
}
