//! Civil-time scheduling for the appointment submission policy.
use crate::time::{civil, SignedDuration, TimeZone, Timestamp};

/// Half-width of each attempt window, in whole seconds.
const WINDOW_RADIUS_SECS: i64 = 30 * 60;
/// Only near-term windows are needed (the plan is rebuilt after each submission or expiry);
/// bounding the list keeps memory and time independent of a very large daily target.
const MAX_WINDOWS: u32 = 24 * 60;

/// Calculate the remaining windows for the Madrid day. The caller refreshes
/// these on submission or when a window expires, rather than on every poll.
pub fn attempt_windows(
    now: Timestamp,
    remaining: u32,
) -> Option<Vec<(Timestamp, Timestamp)>> {
    if remaining == 0 {
        return Some(Vec::new());
    }
    let radius = SignedDuration::seconds(WINDOW_RADIUS_SECS)?;
    let local = TimeZone::madrid().to_local_datetime(now);
    let date = local.date();
    let morning = date.and_hms_opt(9, 0, 0)?;
    let evening = date.and_hms_opt(18, 0, 0)?;
    let midnight = date.succ_opt()?.and_hms_opt(0, 0, 0)?;
    let start = local.max(morning);
    let end = if local < evening { evening } else { midnight };
    let span = (end - start).num_microseconds()?;
    let to_utc = |local: civil::DateTime| TimeZone::madrid().to_local(local);
    (1..=remaining.min(MAX_WINDOWS))
        .map(|index| {
            let center = start
                + SignedDuration::microseconds(
                    (i128::from(span) * i128::from(index) / i128::from(remaining)) as i64,
                )?;
            Some((
                to_utc(morning.max(center - radius))?,
                to_utc(midnight.min(center + radius))?,
            ))
        })
        .collect()
}

pub fn earliest_submission(
    last_submission: Option<Timestamp>,
    restriction_until: Option<Timestamp>,
    minimum_pause: SignedDuration,
) -> Option<Timestamp> {
    match last_submission {
        Some(last) => {
            let ordinary = last.checked_add_signed(minimum_pause)?;
            Some(restriction_until.map_or(ordinary, |restriction| ordinary.max(restriction)))
        }
        None => restriction_until,
    }
}
