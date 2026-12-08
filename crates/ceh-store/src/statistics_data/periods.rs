//! UTC interval arithmetic; local calendar boundaries use Spain's civil timezone.
use crate::statistics_format::StoreError;
use ceh_core::time::{civil, TimeZone, Timestamp};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    All,
    Today,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub start: Option<Timestamp>,
    pub end: Option<Timestamp>,
}
pub fn bounds(period: Period, now: Timestamp) -> Result<Bounds, StoreError> {
    if period == Period::All {
        return Ok(Bounds {
            start: None,
            end: None,
        });
    }
    let date = TimeZone::madrid().to_local_datetime(now).date();
    let next = date.add_days(1).ok_or(StoreError::InvalidTimestamp)?;
    let midnight = |day: civil::Date| {
        match TimeZone::madrid().instant_at(civil::DateTime::from_parts(day, civil::Time::MIN)) {
            ceh_core::time::LocalInstant::Unique(at) => Ok(at),
            ceh_core::time::LocalInstant::Fold(_) | ceh_core::time::LocalInstant::Gap(_) => {
                Err(StoreError::InvalidTimestamp)
            }
        }
    };
    Ok(Bounds {
        start: Some(midnight(date)?),
        end: Some(midnight(next)?),
    })
}
fn clip(
    start: Timestamp,
    end: Timestamp,
    bounds: Bounds,
) -> Option<(Timestamp, Timestamp)> {
    let start = bounds.start.map_or(start, |lower| start.max(lower));
    let end = bounds.end.map_or(end, |upper| end.min(upper));
    (start < end).then_some((start, end))
}
pub fn clipped_seconds(start: Timestamp, end: Timestamp, bounds: Bounds) -> f64 {
    clip(start, end, bounds).map_or(0.0, |(start, end)| {
        (end - start)
            .num_microseconds()
            .map_or(0.0, |v| v as f64 / 1_000_000.0)
    })
}
/// Only confirmed intervals contribute. Gaps and backward clock jumps contribute zero.
pub fn union_seconds(intervals: &[(Timestamp, Timestamp)], bounds: Bounds) -> f64 {
    let mut intervals = intervals
        .iter()
        .filter_map(|&(start, end)| clip(start, end, bounds))
        .collect::<Vec<_>>();
    intervals.sort_unstable();
    let mut merged: Vec<(Timestamp, Timestamp)> = Vec::new();
    for (start, end) in intervals {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
        .into_iter()
        .map(|(start, end)| {
            clipped_seconds(
                start,
                end,
                Bounds {
                    start: None,
                    end: None,
                },
            )
        })
        .sum()
}
