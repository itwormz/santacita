//! Civil-time scheduling for the appointment submission policy.
use crate::time::{civil, LocalInstant, SignedDuration, TimeZone, Timestamp};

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
    let morning = civil::DateTime::from_parts(date, civil::Time::from_hms_opt(9, 0, 0)?);
    let evening = civil::DateTime::from_parts(date, civil::Time::from_hms_opt(18, 0, 0)?);
    let midnight = civil::DateTime::from_parts(date.add_days(1)?, civil::Time::MIN);
    let start = local.max(morning);
    let end = if local < evening { evening } else { midnight };
    let span = (end - start).num_microseconds()?;
    // Only an unambiguous local time converts, as the `single()` call did.
    let to_utc = |local: civil::DateTime| match TimeZone::madrid().instant_at(local) {
        LocalInstant::Unique(at) => Some(at),
        LocalInstant::Fold(_) | LocalInstant::Gap(_) => None,
    };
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

/// Most attempts a planned day (Recogida de TIE) makes: the site allows ten per NIE and per IP a day.
pub const PLANNED_DAY_CAP: u32 = 10;
/// A hot moment takes two attempts: this many seconds after it and [`HOT_SECOND_SECS`] after it.
pub const HOT_FIRST_SECS: i64 = 30;
pub const HOT_SECOND_SECS: i64 = 150;
/// A hot-moment attempt that could not start within this many seconds of its time is skipped.
const HOT_GRACE_SECS: i64 = 60;
/// Ordinary planned attempts move up to this many seconds either way from their even spot in the working hours.
const SPREAD_JITTER_SECS: i64 = 600;
/// An ordinary planned attempt may still start this many seconds after its time.
const SPREAD_GRACE_SECS: i64 = 600;
/// Ordinary planned attempts are never planned closer than this to each other.
const MIN_SPREAD_GAP_SECS: i64 = 20 * 60;
const MINUTES_PER_DAY: u16 = 24 * 60;

/// The working hours and hot moments of a planned day, in minutes after Madrid midnight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayPlan {
    pub from: u16,
    pub until: u16,
    pub hot: Vec<u16>,
}

/// `HH:MM`, 00:00–24:00, as minutes after midnight.
pub fn parse_clock(text: &str) -> Option<u16> {
    let (hours, minutes) = text.trim().split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let (hours, minutes): (u16, u16) = (hours.parse().ok()?, minutes.parse().ok()?);
    let total = hours.checked_mul(60)?.checked_add(minutes)?;
    (minutes < 60 && total <= MINUTES_PER_DAY).then_some(total)
}

impl DayPlan {
    /// `hours` is `HH:MM-HH:MM` with the start before the end; `hot` is `HH:MM` moments separated by spaces or
    /// commas (may be empty). Moments are sorted and duplicates dropped.
    pub fn parse(hours: &str, hot: &str) -> Option<Self> {
        let (from, until) = hours.split_once('-')?;
        let (from, until) = (parse_clock(from)?, parse_clock(until)?);
        if from >= until {
            return None;
        }
        let mut moments = hot
            .split([' ', ','])
            .filter(|part| !part.is_empty())
            .map(|part| parse_clock(part).filter(|minute| *minute < MINUTES_PER_DAY))
            .collect::<Option<Vec<_>>>()?;
        moments.sort_unstable();
        moments.dedup();
        Some(Self { from, until, hot: moments })
    }
}

/// The instant of a Madrid wall-clock time. A time the clock repeats (autumn) is its earlier instant; a time the
/// clock skips (spring, one hour) is read an hour later, so a plan never loses an attempt to the change.
fn madrid_utc(local: civil::DateTime) -> Option<Timestamp> {
    match TimeZone::madrid().instant_at(local) {
        LocalInstant::Unique(at) | LocalInstant::Fold(at) => Some(at),
        LocalInstant::Gap(_) => match TimeZone::madrid().instant_at(local + SignedDuration::seconds(3600)?) {
            LocalInstant::Unique(at) | LocalInstant::Fold(at) => Some(at),
            LocalInstant::Gap(_) => None,
        },
    }
}

fn at_minute(date: civil::Date, minute: u16) -> Option<civil::DateTime> {
    if minute >= MINUTES_PER_DAY {
        return Some(civil::DateTime::from_parts(date.add_days(1)?, civil::Time::MIN));
    }
    let time = civil::Time::from_hms_opt((minute / 60) as i8, (minute % 60) as i8, 0)?;
    Some(civil::DateTime::from_parts(date, time))
}

/// A stable shift in `-SPREAD_JITTER_SECS..=SPREAD_JITTER_SECS` for one planned attempt of one day (splitmix64).
fn jitter(date: civil::Date, index: u32, count: u32) -> i64 {
    let seed = (i64::from(date.year()) as u64) << 32
        ^ (u64::from(date.month() as u8) << 24)
        ^ (u64::from(date.day() as u8) << 16)
        ^ (u64::from(index) << 8)
        ^ u64::from(count);
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z % (2 * SPREAD_JITTER_SECS as u64 + 1)) as i64 - SPREAD_JITTER_SECS
}

/// The planned attempts still ahead today, earliest first, as (planned start, latest start). Hot moments come
/// first (two attempts each, while `remaining` lasts); the rest are spread evenly over what is left of the
/// working hours, each moved by a stable shift of up to ten minutes. Empty when nothing is left today.
pub fn planned_windows(now: Timestamp, remaining: u32, plan: &DayPlan) -> Option<Vec<(Timestamp, Timestamp)>> {
    let local = TimeZone::madrid().to_local_datetime(now);
    let date = local.date();
    let mut windows = Vec::new();
    for minute in &plan.hot {
        for offset in [HOT_FIRST_SECS, HOT_SECOND_SECS] {
            if windows.len() as u32 >= remaining {
                break;
            }
            let at = at_minute(date, *minute)? + SignedDuration::seconds(offset)?;
            if at >= local {
                windows.push((at, at + SignedDuration::seconds(HOT_GRACE_SECS)?));
            }
        }
    }
    let start = local.max(at_minute(date, plan.from)?);
    let end = at_minute(date, plan.until)?;
    if start < end {
        let span = i128::from((end - start).num_microseconds()?);
        // A late start does not crowd the rest of the day into its last minutes: what does not fit at the
        // minimum spacing waits for tomorrow.
        let fits = (span / (i128::from(MIN_SPREAD_GAP_SECS) * 1_000_000)) as u32;
        let spread = remaining.saturating_sub(windows.len() as u32).min(MAX_WINDOWS).min(fits);
        for index in 0..spread {
            let center = start
                + SignedDuration::microseconds((span * i128::from(2 * index + 1) / i128::from(2 * spread)) as i64)?;
            // The shift stays within a quarter of the spacing, so neighbours never come closer than half of it.
            let limit = (span / i128::from(spread) / 4_000_000) as i64;
            let shift = jitter(date, index, spread).clamp(-limit, limit);
            let at = (center + SignedDuration::seconds(shift)?).max(start).min(end);
            // An attempt may start late, but never after the working hours.
            windows.push((at, (at + SignedDuration::seconds(SPREAD_GRACE_SECS)?).min(end)));
        }
    }
    windows.sort();
    windows
        .into_iter()
        .map(|(start, end)| Some((madrid_utc(start)?, madrid_utc(end)?)))
        .collect()
}

/// Whether `now` falls inside today's working hours (Madrid).
pub fn within_working_hours(now: Timestamp, plan: &DayPlan) -> bool {
    let local = TimeZone::madrid().to_local_datetime(now);
    let date = local.date();
    at_minute(date, plan.from).zip(at_minute(date, plan.until)).is_some_and(|(from, until)| from <= local && local < until)
}

/// The start of the working hours on the next Madrid day.
pub fn next_working_start(now: Timestamp, plan: &DayPlan) -> Option<Timestamp> {
    let date = TimeZone::madrid().to_local_datetime(now).date().add_days(1)?;
    madrid_utc(at_minute(date, plan.from)?)
}
