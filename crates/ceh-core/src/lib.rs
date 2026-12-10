//! Browser-independent SantaCita domain contracts.
mod budget;
pub use budget::appointment_budget;
pub use budget::appointment_schedule;
pub use budget::budget_commands;
pub use budget::budget_observer;

mod search;
pub use search::flow;
pub use search::preparation;
pub use search::recognition;
pub use search::lot;
pub use search::recovery;

mod activity;
pub use activity::booking;
pub use activity::journal;
pub use activity::statistics;

pub mod control;
pub mod file_replace;
pub mod model;
pub mod ports;
pub mod profiles;
pub mod time;
pub mod wire;
pub mod timings;
pub mod window_plan;

pub mod input;

mod text;
pub use text::i18n;
use text::python_unicode;
