//! Snoozing or stopping a merge request's reminders (docs/ux-decisions.md "Merge Requests
//! page", the Snooze entries): kept per merge request in `merge_requests.json`
//! (`super::seen`), for the state (reason and start) it was given in only. A snooze ends at a
//! local time (seconds since 1970, like the last reminder); a stop lasts until the state changes.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use super::reminders::ReminderState;

/// The Snooze presets: their labels and hours.
pub const SNOOZE_PRESETS: [(&str, u32); 4] = [
    ("1 hour", 1),
    ("4 hours", 4),
    ("1 day", 24),
    ("1 week", 168),
];

const SECONDS_PER_HOUR: i64 = 3600;

/// The row's words for a snooze's end: the weekday and the local time.
const UNTIL_FORMAT: &str = "%a %H:%M";
/// The same with the date, for a snooze ending more than [`DATE_AFTER` seconds] ahead (a
/// week's would else name today's weekday).
const UNTIL_DATE_FORMAT: &str = "%a %-d %b %H:%M";
const DATE_AFTER: i64 = 6 * 24 * SECONDS_PER_HOUR;

/// A state's reminders snoozed until a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snooze {
    #[serde(flatten)]
    pub state: ReminderState,
    pub until: i64,
}

/// What the user asked of a merge request's reminders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderChoice {
    /// No reminder for `state` until `until` (local), then a fresh one.
    Snooze { state: ReminderState, until: i64 },
    /// No reminder until the state changes.
    Stop(ReminderState),
    /// The usual timing again, at the next check.
    Resume,
}

impl ReminderChoice {
    /// A snooze of `state` for `hours` from `now` (local).
    pub fn snooze(state: ReminderState, hours: u32, now: i64) -> Self {
        let until = now + i64::from(hours) * SECONDS_PER_HOUR;
        Self::Snooze { state, until }
    }
}

/// Where the reminders of a merge request reminded for its current state stand: what its
/// row and menu offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderHold {
    Active,
    Snoozed { until: i64 },
    Stopped,
}

impl ReminderHold {
    /// As of `now` (local): a snooze that ended is active again.
    pub fn at(self, now: i64) -> Self {
        match self {
            Self::Snoozed { until } if until <= now => Self::Active,
            hold => hold,
        }
    }

    /// Snoozed or stopped: "Resume reminders" is offered.
    pub fn held(self) -> bool {
        self != Self::Active
    }

    /// The row's muted words, its snooze's end shown in time zone `zone`, with the date when
    /// it is more than six days after `now`.
    pub fn text(self, zone: &TimeZone, now: i64) -> Option<String> {
        match self {
            Self::Active => None,
            Self::Snoozed { until } => {
                let format = until_format(until - now);
                Some(format!("Snoozed until {}", local_time(until, zone, format)))
            }
            Self::Stopped => Some("Reminders stopped".to_owned()),
        }
    }
}

/// The end's format: with the date when it is more than [`DATE_AFTER`] seconds away.
fn until_format(ahead: i64) -> &'static str {
    if ahead > DATE_AFTER {
        return UNTIL_DATE_FORMAT;
    }
    UNTIL_FORMAT
}

/// `time` (seconds since 1970) as "Fri 14:00" in time zone `zone`, written as `format`.
fn local_time(time: i64, zone: &TimeZone, format: &str) -> String {
    Timestamp::from_second(time).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(zone.clone())
                .strftime(format)
                .to_string()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitlab::reminders::ReminderReason;

    const STATE: ReminderState = ReminderState {
        reason: ReminderReason::YourTurn,
        since: 100,
    };

    #[test]
    fn a_snooze_counts_whole_hours_from_now_and_ends_at_its_time() {
        let choice = ReminderChoice::snooze(STATE, 4, 1_000);
        let until = 1_000 + 4 * 3600;
        assert_eq!(
            choice,
            ReminderChoice::Snooze {
                state: STATE,
                until
            }
        );
        let hold = ReminderHold::Snoozed { until };
        assert_eq!(hold.at(until - 1), hold);
        assert_eq!(hold.at(until), ReminderHold::Active);
        assert!(hold.held() && ReminderHold::Stopped.held() && !ReminderHold::Active.held());
    }

    #[test]
    fn the_rows_words_name_the_local_end_or_the_stop() {
        // Friday 2026-12-18 13:00 UTC is 14:00 an hour east.
        let zone = TimeZone::fixed(jiff::tz::offset(1));
        let until = 1_797_598_800;
        let hold = ReminderHold::Snoozed { until };
        let soon = hold.text(&zone, until - 3600);
        assert_eq!(soon.as_deref(), Some("Snoozed until Fri 14:00"));
        let week = hold.text(&zone, until - 168 * 3600);
        assert_eq!(week.as_deref(), Some("Snoozed until Fri 18 Dec 14:00"));
        let stopped = ReminderHold::Stopped.text(&zone, until);
        assert_eq!(stopped.as_deref(), Some("Reminders stopped"));
        assert_eq!(ReminderHold::Active.text(&zone, until), None);
    }

    #[test]
    fn a_snooze_is_kept_as_its_reason_start_and_end() {
        let snooze = Snooze {
            state: STATE,
            until: 9,
        };
        let json = serde_json::to_string(&snooze).unwrap();
        assert_eq!(json, r#"{"reason":"your_turn","since":100,"until":9}"#);
        assert_eq!(serde_json::from_str::<Snooze>(&json).unwrap(), snooze);
    }
}
