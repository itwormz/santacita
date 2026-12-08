//! Errors and timestamp encoding shared by statistics readers, writers and migration.
use ceh_core::time::{parse_naive_date, parse_naive_datetime, parse_rfc3339, Timestamp};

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

pub(crate) fn parse_time(value: &str) -> Result<Timestamp, StoreError> {
    let time = if let Some(v) = parse_rfc3339(value) {
        v
    } else if let Some(v) = parse_naive_datetime(value, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|| parse_naive_datetime(value, "%Y-%m-%d %H:%M:%S%.f"))
    {
        Timestamp::from_utc(v).ok_or(StoreError::InvalidTimestamp)?
    } else if let Some(v) = parse_naive_date(value, "%Y-%m-%d").and_then(|d| d.and_hms_opt(0, 0, 0)) {
        Timestamp::from_utc(v).ok_or(StoreError::InvalidTimestamp)?
    } else {
        return Err(StoreError::InvalidTimestamp);
    };
    let year = time.to_utc_datetime().year();
    if !(1..=9999).contains(&year) || time.subsec_nanos() >= 1_000_000_000 {
        return Err(StoreError::InvalidTimestamp);
    }
    // `with_nanosecond(nanosecond() / 1000 * 1000)`: drop sub-microsecond digits.
    Timestamp::from_micros(time.as_micros()).ok_or(StoreError::InvalidTimestamp)
}
pub(crate) fn stamp(time: Timestamp) -> String {
    let mut text = time.to_utc_datetime().to_string();
    let micros = time.subsec_micros();
    if micros != 0 {
        text.push_str(&format!(".{micros:06}"));
    }
    text.push_str("+00:00");
    text
}
