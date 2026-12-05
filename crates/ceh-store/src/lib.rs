//! Read-only legacy data adapters. No native vault or browser access.
mod profile_data;
pub use profile_data::legacy_yaml;
pub use profile_data::profiles;
use profile_data::profile_error;
pub use profile_data::profile_write;
pub use profile_data::notification_metadata;

mod statistics_data;
pub use statistics_data::live;
pub use statistics_data::migrate;
pub use statistics_data::notices;
pub use statistics_data::periods;
pub use statistics_data::selection;
pub use statistics_data::statistics;
use statistics_data::statistics_format;
pub use statistics_data::timeline;
pub use statistics_data::writer;

pub mod appointment_budget;

pub mod legacy_import;

pub mod file_lock;
