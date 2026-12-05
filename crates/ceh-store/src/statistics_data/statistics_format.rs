//! Errors and timestamp encoding shared by statistics readers, writers and migration.
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Timelike, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    Unavailable,
    InvalidLegacy,
    UnsupportedSchema,
    BackupConflict,
    Busy,
    Full,
    Corrupt,
    InvalidTimestamp,
}
impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "statistics storage: {self:?}")
    }
}
impl std::error::Error for StoreError {}
impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(code, _) = error {
            match code.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    Self::Busy
                }
                rusqlite::ErrorCode::DiskFull => Self::Full,
                rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase => {
                    Self::Corrupt
                }
                _ => Self::Unavailable,
            }
        } else {
            Self::Unavailable
        }
    }
}
impl From<std::io::Error> for StoreError {
    fn from(_: std::io::Error) -> Self {
        Self::Unavailable
    }
}

pub(crate) fn parse_time(value: &str) -> Result<DateTime<Utc>, StoreError> {
    let time = if let Ok(v) = DateTime::parse_from_rfc3339(value) {
        v.with_timezone(&Utc)
    } else if let Ok(v) = NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f"))
    {
        v.and_utc()
    } else if let Ok(v) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        v.and_hms_opt(0, 0, 0)
            .ok_or(StoreError::InvalidTimestamp)?
            .and_utc()
    } else {
        return Err(StoreError::InvalidTimestamp);
    };
    if time.year() < 1 || time.year() > 9999 || time.nanosecond() >= 1_000_000_000 {
        return Err(StoreError::InvalidTimestamp);
    }
    time.with_nanosecond(time.nanosecond() / 1000 * 1000)
        .ok_or(StoreError::InvalidTimestamp)
}
pub(crate) fn stamp(time: DateTime<Utc>) -> String {
    let mut text = time.format("%Y-%m-%dT%H:%M:%S").to_string();
    let micros = time.nanosecond() / 1000;
    if micros != 0 {
        text.push_str(&format!(".{micros:06}"));
    }
    text.push_str("+00:00");
    text
}
