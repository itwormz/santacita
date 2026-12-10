use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

static PROCESS: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

#[derive(Clone)]
pub(super) struct Outbox {
    path: PathBuf,
    profile: String,
    config: Value,
}

#[derive(serde::Serialize, serde::Deserialize)]
enum Saved {
    Stop { channel: String, config: Value, event: Value, message: String },
    Confirmation { bot: u64, secret: String, chat: i64, message: String },
}

/// A saved notification that is due again, already checked against the current settings.
pub(super) enum Due {
    Stop(DeliveryIntent),
    Confirmation { bot: u64, secret: String, chat: i64, message: String },
}

impl Outbox {
    pub(super) fn open(root: &Path, profile: &str, config: &Value) -> Result<Self, NotificationError> {
        let directory = root.join("data");
        std::fs::create_dir_all(&directory).map_err(|_| NotificationError::SecretStorage)?;
        let path = directory.join("notification-outbox.sqlite3");
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path).map_err(|_| NotificationError::SecretStorage)?;
        let outbox = Self { path, profile: profile.to_owned(), config: config.clone() };
        let db = outbox.connection()?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS notification_outbox (
                id INTEGER PRIMARY KEY, profile TEXT NOT NULL, payload TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending', owner TEXT
            );
            CREATE INDEX IF NOT EXISTS outbox_pending ON notification_outbox(profile, status, id);",
        ).map_err(|_| NotificationError::SecretStorage)?;
        db.execute(
            "UPDATE notification_outbox SET status='unknown' WHERE profile=?1 AND status='sending' AND owner<>?2",
            params![profile, &*PROCESS],
        ).map_err(|_| NotificationError::SecretStorage)?;
        Ok(outbox)
    }

    fn connection(&self) -> Result<Connection, NotificationError> {
        let db = Connection::open(&self.path).map_err(|_| NotificationError::SecretStorage)?;
        db.busy_timeout(Duration::from_millis(200)).map_err(|_| NotificationError::Busy)?;
        Ok(db)
    }

    fn enqueue(&self, saved: &Saved) -> Result<(), NotificationError> {
        let payload = serde_json::to_string(saved).map_err(|_| NotificationError::InvalidConfig)?;
        self.connection()?.execute(
            "INSERT INTO notification_outbox(profile,payload) VALUES(?1,?2)",
            params![self.profile, payload],
        ).map_err(|_| NotificationError::SecretStorage)?;
        Ok(())
    }

    pub(super) fn stop(&self, intent: &DeliveryIntent) -> Result<bool, NotificationError> {
        if intent.event()["event"] != "error" {
            return Ok(false);
        }
        let config = intent.config();
        self.enqueue(&Saved::Stop {
            channel: intent.channel().into(),
            config: json!({"secret_ref":config["secret_ref"], "recipients":config["recipients"]}),
            event: intent.event().clone(),
            message: intent.message().into(),
        })?;
        Ok(true)
    }

    fn claim(&self) -> Result<Option<(i64, String)>, NotificationError> {
        self.connection()?.query_row(
            "UPDATE notification_outbox SET status='sending', owner=?2
             WHERE id=(SELECT id FROM notification_outbox WHERE profile=?1 AND status='pending' ORDER BY id LIMIT 1)
             RETURNING id,payload",
            params![self.profile, &*PROCESS],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|_| NotificationError::SecretStorage)
    }

    fn finish(&self, id: i64, status: &str) -> Result<(), NotificationError> {
        self.connection()?.execute(
            "UPDATE notification_outbox SET status=?2 WHERE id=?1 AND status='sending'",
            params![id, status],
        ).map_err(|_| NotificationError::SecretStorage)?;
        Ok(())
    }

    /// Claims the oldest pending row and checks it against the current settings. A row they no longer allow
    /// (channel off, other bot, recipient unlinked) is closed as failed and nothing is due in this call.
    pub(super) fn next(&self) -> Result<Option<(i64, Due)>, NotificationError> {
        let Some((id, payload)) = self.claim()? else { return Ok(None) };
        let due = match serde_json::from_str::<Saved>(&payload) {
            Ok(Saved::Stop { channel, mut config, event, message }) => {
                let channel = match channel.as_str() {
                    "telegram" => "telegram",
                    "webhook" => "webhook",
                    _ => return self.refuse(id),
                };
                let current = &self.config[channel];
                if current["enabled"] != true || current["secret_ref"] != config["secret_ref"] {
                    return self.refuse(id);
                }
                if channel == "telegram" {
                    let Some(recipients) = config["recipients"].as_array_mut() else { return self.refuse(id) };
                    recipients.retain(|saved| current["recipients"].as_array().is_some_and(|linked|
                        linked.iter().any(|entry| saved["id"] == entry["id"] && saved["type"] == entry["type"])
                    ));
                    if recipients.is_empty() {
                        return self.refuse(id);
                    }
                }
                // A saved stop notice offers no calendar or booking; its text is already in the saved language.
                let language = event["language"].as_str().unwrap_or("ru").to_owned();
                let intent = DeliveryIntent {
                    channel, config, event, message, cancellation: Cancellation::new(), calendar: None, calendar_days: false, booking_document: None, language,
                };
                Due::Stop(intent)
            }
            Ok(Saved::Confirmation { bot, secret, chat, message }) => {
                let current = &self.config["telegram"];
                let linked = current["recipients"].as_array().is_some_and(|recipients| recipients.iter().any(|entry|
                    entry["type"] == "private" && entry["id"].as_str().and_then(|id| id.parse::<i64>().ok()) == Some(chat)
                ));
                if current["enabled"] != true || current["secret_ref"] != secret || !linked {
                    return self.refuse(id);
                }
                Due::Confirmation { bot, secret, chat, message }
            }
            Err(_) => return self.refuse(id),
        };
        Ok(Some((id, due)))
    }

    fn refuse(&self, id: i64) -> Result<Option<(i64, Due)>, NotificationError> {
        self.finish(id, "failed").map(|()| None)
    }

    /// Records how the delivery of a claimed row ended.
    pub(super) fn settle(&self, id: i64, result: Result<DeliveryOutcome, NotificationError>) -> Result<(), NotificationError> {
        let status = match result {
            Ok(DeliveryOutcome::TelegramAccepted | DeliveryOutcome::Webhook { .. }) => "delivered",
            Err(NotificationError::SecretStorage | NotificationError::InvalidConfig) => "failed",
            _ => "unknown",
        };
        self.finish(id, status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_survives_reopen_and_interrupted_delivery_is_never_replayed() {
        let root = tempfile::tempdir().unwrap();
        let data = Saved::Confirmation { bot: 12345, secret: "reference-only".into(), chat: 1, message: "fixture".into() };
        let outbox = Outbox::open(root.path(), "p", &Value::Null).unwrap();
        for _ in 0..1_000 { outbox.enqueue(&data).unwrap(); }
        let (first, _) = outbox.claim().unwrap().unwrap();
        outbox.connection().unwrap().execute("UPDATE notification_outbox SET owner='previous-process' WHERE id=?1", [first]).unwrap();
        drop(outbox);
        let reopened = Outbox::open(root.path(), "p", &Value::Null).unwrap();
        let db = reopened.connection().unwrap();
        let count: i64 = db.query_row("SELECT count(*) FROM notification_outbox WHERE status='pending'", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 999);
        let status: String = db.query_row("SELECT status FROM notification_outbox WHERE id=?1", [first], |row| row.get(0)).unwrap();
        assert_eq!(status, "unknown");
        assert_ne!(reopened.claim().unwrap().unwrap().0, first);
    }
}
