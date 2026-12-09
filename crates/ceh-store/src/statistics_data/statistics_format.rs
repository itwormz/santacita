//! Errors and timestamp encoding shared by statistics readers, writers and migration.
use ceh_core::{time::Timestamp, wire};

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
    wire::parse_store_stamp(value).ok_or(StoreError::InvalidTimestamp)
}
pub(crate) fn stamp(time: Timestamp) -> String {
    wire::store_stamp(&time)
}
