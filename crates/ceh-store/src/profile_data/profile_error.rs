//! Profile edit failures shared by the writer and the notification settings codec.
#[derive(Debug, PartialEq, Eq)]
pub enum ProfileWriteError {
    Read,
    Conflict,
    Validation(Vec<String>),
    Unavailable,
    Limit,
}
