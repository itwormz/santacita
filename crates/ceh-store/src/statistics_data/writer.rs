//! Typed writes compatible with the existing event/episode schema.
use crate::statistics_format::{StoreError, parse_time};
use ceh_core::{
    model::{DocumentId, Observation},
    statistics::{EventScope, EvidenceId, PublicEvent},
    time::{rfc3339_micros, rfc3339_secs, SignedDuration, TimeZone, Timestamp},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
fn at(value: i64) -> Result<String, StoreError> {
    let time = Timestamp::from_millis(value)
        .filter(|time| (1..=9999).contains(&time.to_utc_datetime().year()))
        .ok_or(StoreError::InvalidTimestamp)?;
    Ok(if time.subsec_micros() == 0 {
        rfc3339_secs(&time)
    } else {
        rfc3339_micros(&time)
    })
}
/// `format("%Y-%m-%dT%H")` of the UTC calendar time: the hour bucket a segment starts in.
fn utc_hour(value: Timestamp) -> String {
    let local = value.to_utc_datetime();
    format!(
        "{:04}-{:02}-{:02}T{:02}",
        local.year(),
        local.month(),
        local.day(),
        local.hour()
    )
}
fn name<T: serde::Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_value(value)
        .map_err(|_| StoreError::Corrupt)?
        .as_str()
        .map(str::to_owned)
        .ok_or(StoreError::Corrupt)
}
/// Segments of active time that follow each other within this many milliseconds are one segment. Two clocks leave
/// a few microseconds of gap or overlap (on a real database 99.8 % of the heartbeats join within 1.5 ms); a paused
/// or manual phase, or a late heartbeat, leaves a longer gap and starts a new row.
const MERGE_TOLERANCE_MS: i64 = 5;
/// The gaps and overlaps inside one row may not add up to more than this: the length of a row and the seconds
/// counted in it differ by at most this much, so the time before any moment inside a row is exact to it.
const MERGE_DRIFT_MS: f64 = 10.0;
/// A stretch of active time: the seconds counted between `start` and `end` of one session.
struct Segment {
    profile: String,
    session: String,
    start: Timestamp,
    end: Timestamp,
    seconds: f64,
}
impl Segment {
    /// Whether `next` continues this segment: it follows within the tolerance, moves the end forward, starts in the
    /// same UTC hour (a day boundary or a long stretch is never hidden in one row) and the row stays exact.
    fn joins(&self, next: &Segment) -> bool {
        next.start >= self.start
            && next.end > self.end
            && (next.start - self.end).abs()
                <= SignedDuration::milliseconds(MERGE_TOLERANCE_MS).expect("constant duration")
            && utc_hour(self.start) == utc_hour(next.start)
            && ((next.end - self.start).num_microseconds().unwrap_or(i64::MAX) as f64 / 1e6 - (self.seconds + next.seconds)).abs() * 1000.0
                <= MERGE_DRIFT_MS
    }
}
fn format_time(value: Timestamp) -> String {
    if value.subsec_micros() == 0 {
        rfc3339_secs(&value)
    } else {
        rfc3339_micros(&value)
    }
}
/// Merges the one-row-per-heartbeat active time that earlier versions wrote into long segments, with the same
/// rule as `add_active`, and marks the file (`PRAGMA user_version=1`) in the same transaction. Returns how many rows
/// were removed; the total of seconds does not change. It runs once per file, over raw heartbeats (a file that is
/// already marked is left alone, checked with the write lock held): the gaps inside rows that are already merged are
/// not known.
pub fn compact_active(db: &mut Connection) -> Result<usize, StoreError> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Decided here, with the write lock held: a writer that marked the file after the caller looked has merged rows
    // in it, and those are not merged again.
    let marked: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if marked >= 1 {
        return Ok(0);
    }
    let mut merged: Vec<Segment> = Vec::new();
    let mut before = 0usize;
    {
        let mut statement = tx.prepare("SELECT profile,session,start,end,seconds FROM active ORDER BY profile,session,start,end")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let next = Segment {
                profile: row.get(0)?,
                session: row.get(1)?,
                start: parse_time(&row.get::<_, String>(2)?)?,
                end: parse_time(&row.get::<_, String>(3)?)?,
                seconds: row.get(4)?,
            };
            before += 1;
            match merged.last_mut() {
                Some(last) if last.profile == next.profile && last.session == next.session && last.joins(&next) => {
                    last.end = next.end;
                    last.seconds += next.seconds;
                }
                _ => merged.push(next),
            }
        }
    }
    if merged.len() < before {
        tx.execute("DELETE FROM active", [])?;
        let mut insert = tx.prepare("INSERT INTO active(profile,session,start,end,seconds) VALUES (?1,?2,?3,?4,?5)")?;
        for segment in &merged {
            insert.execute(params![segment.profile, segment.session, format_time(segment.start), format_time(segment.end), segment.seconds])?;
        }
        drop(insert);
    }
    // The file is marked in the same transaction: once the rows are merged the marker is there, and a crash cannot
    // leave one without the other. `user_version` is used because the `metadata` table is a storage contract.
    tx.execute_batch("PRAGMA user_version=1")?;
    tx.commit()?;
    Ok(before.saturating_sub(merged.len()))
}
fn activity_days(
    db: &Connection,
    scope: &EventScope,
    start: Timestamp,
    end: Timestamp,
) -> Result<(), StoreError> {
    if start >= end {
        return Ok(());
    }
    let mut day = TimeZone::madrid().to_local_datetime(start).date();
    let last = TimeZone::madrid()
        .to_local_datetime(end - SignedDuration::microseconds(1).expect("constant duration"))
        .date();
    while day <= last {
        db.execute(
            "INSERT OR IGNORE INTO activity_days VALUES (?1,?2)",
            params![scope.profile.as_str(), day.to_string()],
        )?;
        day = day.succ_opt().ok_or(StoreError::InvalidTimestamp)?;
    }
    Ok(())
}
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Start,
    Finish,
    EffortStarted,
    FlowStart,
    FlowRestart,
    ManualRequired,
    Pause,
    Resume,
    Handoff,
    FatalError,
    HttpResponse,
    NetworkError,
    Timeout,
    ApplicantSubmitted,
    OfficeSelected,
    OfficeSubmitted,
    Recovery,
    RecoveryButton,
    InteractionRetry,
    Action,
    ActionCompleted,
    ActionInterrupted,
    Wait,
    BrowserSessionStarted,
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActivityEvidence {
    pub codes: Vec<String>,
    pub http_status: Option<u16>,
    pub browser_generation: Option<u64>,
    pub previous_stage: Option<ceh_core::model::PageKind>,
    pub initiator: Option<Initiator>,
}
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Initiator {
    User,
    Automatic,
}
pub struct StatisticsWriter<'a> {
    db: &'a mut Connection,
}
impl<'a> StatisticsWriter<'a> {
    pub fn new(db: &'a mut Connection) -> Self {
        Self { db }
    }
    pub fn activity(
        &mut self,
        scope: &EventScope,
        kind: ActivityKind,
        timestamp: i64,
        stage: Option<ceh_core::model::PageKind>,
        mode: &str,
        evidence: &ActivityEvidence,
    ) -> Result<(), StoreError> {
        let kind = name(&kind)?;
        let timestamp = at(timestamp)?;
        let stage = stage.as_ref().map(name).transpose()?.unwrap_or_default();
        let mode = if [
            "",
            "working",
            "waiting",
            "recovery",
            "manual",
            "paused",
            "finished",
            "booking_handoff",
            "unobserved",
            "unknown",
        ]
        .contains(&mode)
        {
            mode
        } else {
            "unknown"
        };
        const CODES: &[&str] = &[
            "loading",
            "unknown",
            "ambiguous",
            "known",
            "known_variant",
            "http_429",
            "http_5xx",
            "server_error",
            "rate_limited",
            "blocked",
            "expired",
            "no_appointments",
            "operation_code",
            "network_error",
            "timeout",
        ];
        let codes = evidence
            .codes
            .iter()
            .filter(|code| CODES.contains(&code.as_str()))
            .collect::<Vec<_>>();
        let mut safe = json!({"codes":codes,"http_status":evidence.http_status.filter(|status|(100..=599).contains(status))});
        if let Some(generation) = evidence.browser_generation {
            safe["browser_generation"] = json!(generation);
        }
        if let Some(stage) = evidence.previous_stage {
            safe["previous_stage"] =
                serde_json::to_value(stage).map_err(|_| StoreError::Corrupt)?;
        }
        if let Some(initiator) = evidence.initiator {
            safe["initiator"] = serde_json::to_value(initiator).map_err(|_| StoreError::Corrupt)?;
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO events(profile,identity,kind,time,session,stage,mode,counted,offices,evidence) VALUES (?1,NULL,?2,?3,?4,?5,?6,0,'[]',?7)",params![scope.profile.as_str(),kind,timestamp,scope.session.as_str(),stage,mode,safe.to_string()])?;
        if ![
            "finish",
            "start",
            "pause",
            "resume",
            "handoff",
            "manual_required",
            "fatal_error",
        ]
        .contains(&kind.as_str())
        {
            tx.execute(
                "INSERT OR IGNORE INTO activity_days VALUES (?1,?2)",
                params![
                    scope.profile.as_str(),
                    TimeZone::madrid()
                        .to_local_datetime(parse_time(&timestamp)?)
                        .date()
                        .to_string()
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn counter(&mut self, event: &PublicEvent) -> Result<bool, StoreError> {
        let kind = name(&event.key.kind)?;
        let scope = &event.key.scope;
        let id = match &event.key.identity {
            EvidenceId::Document(id) => id.as_str(),
            EvidenceId::Operation(id) => id.as_str(),
        };
        let identity = digest(&format!(
            "{}:{}:{id}:{kind}",
            scope.profile.as_str(),
            scope.session.as_str()
        ));
        let timestamp = at(event.at)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut evidence = json!({"codes":[],"http_status":null});
        if event.booking_details.office.is_some() || !event.booking_details.offers.is_empty() {
            evidence["booking_details"] =
                serde_json::to_value(&event.booking_details).map_err(|_| StoreError::Corrupt)?;
        }
        let inserted=tx.execute("INSERT OR IGNORE INTO events(profile,identity,kind,time,session,stage,mode,counted,offices,evidence) VALUES (?1,?2,?3,?4,?5,'','',?6,?7,?8)",params![scope.profile.as_str(),identity,kind,timestamp,scope.session.as_str(),i64::from(event.counted),serde_json::to_string(&event.offices).map_err(|_|StoreError::Corrupt)?,evidence.to_string()])?;
        if inserted > 0 {
            let day = TimeZone::madrid()
                .to_local_datetime(parse_time(&timestamp)?)
                .date()
                .to_string();
            tx.execute(
                "INSERT OR IGNORE INTO activity_days VALUES (?1,?2)",
                params![scope.profile.as_str(), day],
            )?;
        }
        tx.commit()?;
        Ok(inserted > 0)
    }
    pub fn enrich_booking(
        &mut self,
        scope: &EventScope,
        document: &DocumentId,
        raw: &Value,
    ) -> Result<bool, StoreError> {
        let details = ceh_core::booking::normalize_booking_details(raw);
        if details.office.is_none() && details.offers.is_empty() {
            return Ok(false);
        }
        let identity = digest(&format!(
            "{}:{}:{}:booking",
            scope.profile.as_str(),
            scope.session.as_str(),
            document.as_str()
        ));
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old:Option<(i64,String)>=tx.query_row("SELECT id,evidence FROM events WHERE profile=?1 AND identity=?2 AND kind='booking'",params![scope.profile.as_str(),identity],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let Some((id, raw)) = old else {
            return Ok(false);
        };
        let mut evidence: Value = serde_json::from_str(&raw).map_err(|_| StoreError::Corrupt)?;
        if !evidence.is_object() {
            evidence = json!({});
        }
        evidence["booking_details"] =
            serde_json::to_value(details).map_err(|_| StoreError::Corrupt)?;
        tx.execute(
            "UPDATE events SET evidence=?1 WHERE id=?2",
            params![evidence.to_string(), id],
        )?;
        tx.commit()?;
        Ok(true)
    }
    pub fn start_session(
        &mut self,
        scope: &EventScope,
        timestamp: i64,
        context: &Value,
    ) -> Result<(), StoreError> {
        let timestamp = at(timestamp)?;
        let mut safe = serde_json::Map::new();
        for (key, allowed) in [
            ("authentication", &["certificate", "clave"][..]),
            ("auth", &["certificate", "clave"]),
            ("clave_method", &["movil", "permanente"]),
            ("no_slots_mode", &["salir", "reload", "repeat"]),
            ("applicant_no_slots_mode", &["wait", "continue"]),
            ("procedure", &["huellas", "regreso"]),
            ("browser", &["firefox", "chrome", "brave", "edge", "chromium", "camoufox"]),
            ("app_version", &["historical"]),
        ] {
            if let Some(value) = context[key].as_str()
                && allowed.contains(&value)
            {
                safe.insert(key.into(), json!(value));
            }
        }
        for key in ["platform", "os"] {
            if let Some(value) = context[key].as_str()
                && ["Darwin", "Windows", "Linux"].contains(&value)
            {
                safe.insert(key.into(), json!(value));
            }
        }
        if let Some(value) = context["architecture"].as_str()
            && ["arm64", "aarch64", "x86_64", "AMD64", "i386", "x86"].contains(&value)
        {
            safe.insert("architecture".into(), json!(value));
        }
        if let Some(value) = context["app_version"].as_str()
            && regex::Regex::new(r"^[0-9]+\.[0-9]+\.[0-9]+(?:[.+-][A-Za-z0-9.-]+)?$")
                .expect("fixed version pattern")
                .is_match(value)
        {
            safe.insert("app_version".into(), json!(value));
        }
        static CATALOG: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../../catalogs/snapshot-2026-08-12.json"))
                .expect("shipped public catalog")
        });
        if let Some(value) = context["province"].as_str()
            && CATALOG["selectors"]["provinces"]["options"]
                .as_array()
                .is_some_and(|options| options.iter().any(|option| option["label"] == value))
        {
            safe.insert("province".into(), json!(value));
        }
        self.db.execute(
            "INSERT OR IGNORE INTO sessions VALUES (?1,?2,?3,NULL,?3,'',?4)",
            params![
                scope.profile.as_str(),
                scope.session.as_str(),
                timestamp,
                Value::Object(safe).to_string()
            ],
        )?;
        Ok(())
    }
    pub fn end_session(
        &mut self,
        scope: &EventScope,
        timestamp: i64,
        reason: &str,
    ) -> Result<(), StoreError> {
        let timestamp = at(timestamp)?;
        let reason = if [
            "completed",
            "failed",
            "stopped",
            "interrupted",
            "historical_finish",
            "last_observation",
        ]
        .contains(&reason)
        {
            reason
        } else {
            "unknown"
        };
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE sessions SET end=?1,last_seen=?1,reason=?2 WHERE profile=?3 AND session=?4",
            params![
                timestamp,
                reason,
                scope.profile.as_str(),
                scope.session.as_str()
            ],
        )?;
        tx.execute(
            "UPDATE episodes SET end=last_seen WHERE profile=?1 AND session=?2 AND end IS NULL",
            params![scope.profile.as_str(), scope.session.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn heartbeat(&mut self, scope: &EventScope, timestamp: i64) -> Result<(), StoreError> {
        let timestamp = at(timestamp)?;
        let lower = parse_time(&timestamp)? - SignedDuration::seconds(35).expect("constant duration");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE sessions SET last_seen=?1 WHERE profile=?2 AND session=?3 AND end IS NULL",
            params![timestamp, scope.profile.as_str(), scope.session.as_str()],
        )?;
        let phases = {
            let mut statement=tx.prepare("SELECT id,last_seen FROM episodes WHERE profile=?1 AND session=?2 AND kind='phase' AND end IS NULL")?;
            statement
                .query_map(
                    params![scope.profile.as_str(), scope.session.as_str()],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
                )?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (id, last) in phases {
            if parse_time(&last)? >= lower {
                tx.execute(
                    "UPDATE episodes SET last_seen=?1 WHERE id=?2",
                    params![timestamp, id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn add_active(
        &mut self,
        scope: &EventScope,
        seconds: f64,
        timestamp: i64,
    ) -> Result<(), StoreError> {
        if !seconds.is_finite() || seconds < 0.0 || seconds * 1_000_000.0 >= i64::MAX as f64 {
            return Err(StoreError::InvalidTimestamp);
        }
        if seconds == 0.0 {
            return Ok(());
        }
        let end = parse_time(&at(timestamp)?)?;
        let start = end
            .checked_sub_signed(
                SignedDuration::microseconds((seconds * 1_000_000.0).round_ties_even() as i64)
                    .ok_or(StoreError::InvalidTimestamp)?,
            )
            .ok_or(StoreError::InvalidTimestamp)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        activity_days(&tx, scope, start, end)?;
        let format = format_time;
        // A heartbeat that continues the session's last segment extends it: a search that runs for weeks would
        // otherwise add a row every few seconds, and every statistics call reads all of them.
        let lower = start
            - SignedDuration::hours(1).expect("constant duration")
            - SignedDuration::milliseconds(MERGE_TOLERANCE_MS).expect("constant duration");
        let last: Option<(i64, String, String, f64)> = tx
            .query_row(
                "SELECT id,start,end,seconds FROM active WHERE profile=?1 AND start>=?2 AND start<=?3 AND session=?4 ORDER BY start DESC LIMIT 1",
                params![scope.profile.as_str(), rfc3339_micros(&lower), format(start), scope.session.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let this = Segment { profile: scope.profile.as_str().to_owned(), session: scope.session.as_str().to_owned(), start, end, seconds };
        if let Some((id, last_start, last_end, last_seconds)) = last {
            let previous = Segment {
                profile: this.profile.clone(),
                session: this.session.clone(),
                start: parse_time(&last_start)?,
                end: parse_time(&last_end)?,
                seconds: last_seconds,
            };
            // A heartbeat that does not move the end forward (the wall clock was corrected back) is not a
            // continuation: it is kept as its own row, as before, and its seconds are not lost.
            if previous.joins(&this) {
                tx.execute(
                    "UPDATE active SET end=?1,seconds=?2 WHERE id=?3",
                    params![format(end), last_seconds + seconds, id],
                )?;
                // A file that has a merged row is marked in the same transaction: a merge of old rows that failed
                // earlier must not be retried over rows whose inner gaps it does not know.
                tx.execute_batch("PRAGMA user_version=1")?;
                tx.commit()?;
                return Ok(());
            }
        }
        tx.execute("INSERT OR IGNORE INTO active(profile,session,start,end,seconds) VALUES (?1,?2,?3,?4,?5)",params![scope.profile.as_str(),scope.session.as_str(),format(start),format(end),seconds])?;
        tx.commit()?;
        Ok(())
    }
    pub fn page(
        &mut self,
        scope: &EventScope,
        observed: &Observation,
        timestamp: i64,
    ) -> Result<(), StoreError> {
        let stage = name(&observed.kind)?;
        let recognition = if stage == "loading" {
            "loading"
        } else if stage == "unknown" {
            "unknown"
        } else {
            "known"
        };
        let codes = if observed.operation_code {
            vec!["operation_code"]
        } else {
            vec![]
        };
        self.episode(
            scope,
            "page",
            &stage,
            "",
            observed.document.as_str(),
            timestamp,
            recognition,
            &codes,
            &observed.variant,
        )
    }
    pub fn phase(
        &mut self,
        scope: &EventScope,
        mode: &str,
        timestamp: i64,
    ) -> Result<(), StoreError> {
        if mode == "unobserved" {
            self.db.execute(
                "UPDATE episodes SET end=last_seen WHERE profile=?1 AND session=?2 AND end IS NULL",
                params![scope.profile.as_str(), scope.session.as_str()],
            )?;
        }
        let mode = if [
            "working",
            "waiting",
            "recovery",
            "manual",
            "paused",
            "finished",
            "booking_handoff",
            "unobserved",
            "unknown",
        ]
        .contains(&mode)
        {
            mode
        } else {
            "unknown"
        };
        self.episode(scope, "phase", "", mode, "", timestamp, "known", &[], "")
    }
    #[allow(clippy::too_many_arguments)]
    fn episode(
        &mut self,
        scope: &EventScope,
        kind: &str,
        stage: &str,
        mode: &str,
        document: &str,
        timestamp: i64,
        recognition: &str,
        codes: &[&str],
        variant: &str,
    ) -> Result<(), StoreError> {
        let timestamp = at(timestamp)?;
        let variant = if variant.len() == 64
            && variant
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            variant
        } else {
            ""
        };
        let document = digest(document);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if kind == "page" && stage == "applicant_no_slots" {
            // One banner per (session, document), counted at its earliest observation (Python 0.3.x).
            tx.execute(
                "INSERT INTO applicant_notices VALUES (?1,?2,?3,?4) ON CONFLICT(profile,session,document) DO UPDATE SET start=MIN(start,excluded.start)",
                params![scope.profile.as_str(), scope.session.as_str(), document, timestamp],
            )?;
        }
        type Current = (i64, String, String, String, String, String, String);
        let current:Option<Current>=tx.query_row("SELECT id,stage,mode,last_seen,recognition,evidence,variant FROM episodes WHERE profile=?1 AND session=?2 AND kind=?3 AND end IS NULL ORDER BY id DESC LIMIT 1",params![scope.profile.as_str(),scope.session.as_str(),kind],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional()?;
        if let Some((_, old_stage, _, _, _, _, _)) = &current
            && kind == "page"
            && stage == "loading"
            && [
                "expired",
                "blocked",
                "server_error",
                "rate_limited",
                "unknown",
            ]
            .contains(&old_stage.as_str())
        {
            return Ok(());
        }
        let mut continuous = if let Some((_, _, _, last, _, _, _)) = &current {
            (parse_time(&timestamp)? - parse_time(last)?)
                <= SignedDuration::seconds(35).expect("constant duration")
        } else {
            false
        };
        if current.is_some() && kind == "page" && !continuous {
            let pulse:Option<String>=tx.query_row("SELECT last_seen FROM episodes WHERE profile=?1 AND session=?2 AND kind='phase' AND end IS NULL AND mode!='unobserved' ORDER BY id DESC LIMIT 1",params![scope.profile.as_str(),scope.session.as_str()],|r|r.get(0)).optional()?;
            if let Some(pulse) = pulse {
                let delta = parse_time(&timestamp)? - parse_time(&pulse)?;
                continuous = delta >= SignedDuration::seconds(0).expect("constant duration")
                    && delta <= SignedDuration::seconds(35).expect("constant duration");
            }
        }
        let same =
            if let Some((_, old_stage, old_mode, _, old_recognition, old_codes, old_variant)) =
                &current
            {
                let old_codes: Vec<String> =
                    serde_json::from_str(old_codes).map_err(|_| StoreError::Corrupt)?;
                old_stage == stage
                    && old_mode == mode
                    && (kind != "page"
                        || (old_recognition == recognition
                            && old_codes
                                .iter()
                                .map(String::as_str)
                                .collect::<std::collections::BTreeSet<_>>()
                                == codes.iter().copied().collect()
                            && old_variant == variant))
            } else {
                false
            };
        if continuous && same {
            let (id, _, _, _, _, _, old_variant) = current.unwrap();
            tx.execute("UPDATE episodes SET last_seen=?1,recognition=?2,evidence=?3,variant=?4 WHERE id=?5",params![timestamp,recognition,serde_json::to_string(codes).map_err(|_|StoreError::Corrupt)?,if variant.is_empty(){old_variant.as_str()}else{variant},id])?;
        } else {
            if let Some((id, _, _, last, _, _, _)) = current {
                tx.execute(
                    "UPDATE episodes SET end=?1,last_seen=?2,confirmed=?3 WHERE id=?4",
                    params![
                        if continuous {
                            timestamp.as_str()
                        } else {
                            last.as_str()
                        },
                        if continuous && kind != "page" {
                            timestamp.as_str()
                        } else {
                            last.as_str()
                        },
                        i64::from(continuous),
                        id
                    ],
                )?;
            }
            tx.execute("INSERT INTO episodes(profile,session,kind,stage,mode,document,start,last_seen,recognition,evidence,variant) VALUES (?1,?2,?3,?4,?5,?6,?7,?7,?8,?9,?10)",params![scope.profile.as_str(),scope.session.as_str(),kind,stage,mode,document,timestamp,recognition,serde_json::to_string(codes).map_err(|_|StoreError::Corrupt)?,variant])?;
        }
        tx.commit()?;
        Ok(())
    }
}
