//! Command outcomes shared by the BiDi transport and the CDP adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidEndpoint,
    InvalidData,
    PendingCommand,
    Unavailable,
    Rejected,
    EventOverflow,
    /// Chrome: an input gesture failed before any button or key went down, so the page saw nothing but cursor moves.
    NotPerformed,
}
