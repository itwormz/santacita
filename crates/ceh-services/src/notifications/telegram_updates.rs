//! One cursor per bot. Office, calendar and control subscribers receive only
//! their own updates, whichever subscriber happens to drive the next poll.
use super::{HttpDelivery, NotificationError, Telegram};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, mpsc},
    time::{Duration, Instant},
};

pub(super) const BUTTON_LIFETIME: Duration = Duration::from_secs(300);
pub(super) fn button_deadline() -> Instant {
    Instant::now() + BUTTON_LIFETIME
}
static STREAMS: LazyLock<Mutex<HashMap<u64, Arc<Stream>>>> = LazyLock::new(Mutex::default);

type Filter = Box<dyn Fn(&Value) -> bool + Send + Sync>;
type Route = (Filter, mpsc::SyncSender<Value>);

#[derive(Default)]
struct Stream {
    offset: Mutex<Option<i64>>,
    routes: Mutex<HashMap<uuid::Uuid, Route>>,
}

impl Stream {
    fn dispatch(
        &self,
        mut updates: Vec<Value>,
        offset: &mut Option<i64>,
    ) -> Result<(), NotificationError> {
        updates.sort_by_key(|update| update["update_id"].as_i64());
        let routes = self.routes.lock().map_err(|_| NotificationError::Busy)?;
        for update in updates {
            let Some(next) = update["update_id"]
                .as_i64()
                .and_then(|id| id.checked_add(1))
            else {
                continue;
            };
            if offset.is_some_and(|position| next <= position) {
                continue;
            }
            *offset = Some(next);
            for (filter, sender) in routes.values() {
                if filter(&update) {
                    let _ = sender.try_send(update.clone());
                }
            }
        }
        Ok(())
    }
}

pub(super) struct Subscription {
    stream: Arc<Stream>,
    id: uuid::Uuid,
    receiver: mpsc::Receiver<Value>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Ok(mut routes) = self.stream.routes.lock() {
            routes.remove(&self.id);
        }
    }
}

impl Subscription {
    pub(super) fn new(
        telegram: &Telegram,
        filter: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Result<Self, NotificationError> {
        let stream = STREAMS
            .lock()
            .map_err(|_| NotificationError::Busy)?
            .entry(telegram.bot_id()?)
            .or_default()
            .clone();
        let id = uuid::Uuid::new_v4();
        let (sender, receiver) = mpsc::sync_channel(256);
        stream
            .routes
            .lock()
            .map_err(|_| NotificationError::Busy)?
            .insert(id, (Box::new(filter), sender));
        Ok(Self {
            stream,
            receiver,
            id,
        })
    }

    pub(super) fn updates(
        &self,
        telegram: &Telegram,
        http: &HttpDelivery,
        current: impl Fn() -> bool,
    ) -> Result<Vec<Value>, NotificationError> {
        let queued: Vec<_> = self.receiver.try_iter().collect();
        if !queued.is_empty() {
            return Ok(queued);
        }
        let Ok(mut offset) = self.stream.offset.try_lock() else {
            return Ok(Vec::new());
        };
        let mut query =
            json!({"timeout":1,"limit":100,"allowed_updates":["message","callback_query"]});
        if let Some(position) = *offset {
            query["offset"] = json!(position);
        }
        let Value::Array(updates) = telegram.call(http, "getUpdates", query, current)? else {
            return Err(NotificationError::InvalidResponse);
        };
        self.stream.dispatch(updates, &mut offset)?;
        Ok(self.receiver.try_iter().collect())
    }
}

/// A callback binds the sender to the private chat and exact message.
pub(super) fn private_callback(update: &Value) -> Option<(i64, i64, &str, &str)> {
    let query = &update["callback_query"];
    let message = &query["message"];
    let chat = message["chat"]["id"].as_i64()?;
    if chat <= 0
        || message["chat"]["type"] != "private"
        || query["from"]["id"].as_i64() != Some(chat)
    {
        return None;
    }
    Some((
        chat,
        message["message_id"].as_i64()?,
        query["id"].as_str()?,
        query["data"].as_str()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bot_routes_an_ordered_batch_to_all_registered_handlers_once() {
        let bot = Telegram::new("88419:synthetic").unwrap();
        let other_bot = Telegram::new("88420:synthetic").unwrap();
        let menu = Subscription::new(&bot, |u| u["route"] == "menu").unwrap();
        let office = Subscription::new(&bot, |u| u["route"] == "office").unwrap();
        let calendar = Subscription::new(&bot, |u| u["route"] == "calendar").unwrap();
        let unrelated = Subscription::new(&other_bot, |_| true).unwrap();
        let batch = vec![
            json!({"update_id":4,"route":"office"}),
            json!({"update_id":9,"route":"calendar"}),
            json!({"update_id":2,"route":"office"}),
            json!({"update_id":3,"route":"menu"}),
        ];
        let mut offset = None;
        menu.stream.dispatch(batch.clone(), &mut offset).unwrap();
        menu.stream.dispatch(batch, &mut offset).unwrap();
        assert_eq!(offset, Some(10));
        assert_eq!(menu.receiver.try_iter().count(), 1);
        assert_eq!(calendar.receiver.try_iter().count(), 1);
        assert_eq!(
            office
                .receiver
                .try_iter()
                .map(|u| u["update_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [2, 4]
        );
        assert_eq!(unrelated.receiver.try_iter().count(), 0);
    }
}
