//! Commands sent at the pace the bridge accepts: about 10 a second for a light and one
//! a second for a group of lights. While a slider moves, only its latest value is sent:
//! commands for the same target waiting their turn are merged, the newer values
//! winning.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::state::merge;

/// Shortest time between two commands to one light.
pub const LIGHT_EVERY: Duration = Duration::from_millis(100);
/// Shortest time between two commands to a group of lights.
pub const GROUP_EVERY: Duration = Duration::from_millis(1000);

/// The shortest time between two commands to a resource of this type.
pub fn interval(rtype: &str) -> Duration {
    if rtype == "grouped_light" {
        GROUP_EVERY
    } else {
        LIGHT_EVERY
    }
}

/// Where a command goes: the resource's type and id.
pub type Target = (String, String);

#[derive(Debug, Default)]
struct Slot {
    last_sent: Option<Instant>,
    waiting: Option<Value>,
}

/// The pace of commands, per target. Pure logic: the caller gives the time.
#[derive(Debug, Default)]
pub struct Throttle {
    slots: HashMap<Target, Slot>,
}

impl Throttle {
    /// A new command: returned to send at once when the target's interval has passed,
    /// otherwise kept (merged into what already waits) until [`Throttle::due`].
    pub fn offer(&mut self, target: Target, body: Value, now: Instant) -> Option<Value> {
        let every = interval(&target.0);
        let slot = self.slots.entry(target).or_default();
        let free = slot.last_sent.is_none_or(|t| now >= t + every);
        if free && slot.waiting.is_none() {
            slot.last_sent = Some(now);
            return Some(body);
        }
        match &mut slot.waiting {
            Some(w) => merge(w, &body),
            None => slot.waiting = Some(body),
        }
        None
    }

    /// The commands whose turn has come.
    pub fn due(&mut self, now: Instant) -> Vec<(Target, Value)> {
        let mut out = Vec::new();
        for (target, slot) in &mut self.slots {
            let every = interval(&target.0);
            if slot.waiting.is_some() && slot.last_sent.is_none_or(|t| now >= t + every) {
                slot.last_sent = Some(now);
                out.extend(slot.waiting.take().map(|b| (target.clone(), b)));
            }
        }
        out
    }

    /// When the next waiting command is due, if any waits.
    pub fn next_due(&self) -> Option<Instant> {
        self.slots
            .iter()
            .filter(|(_, s)| s.waiting.is_some())
            .map(|(t, s)| {
                s.last_sent
                    .map_or_else(Instant::now, |l| l + interval(&t.0))
            })
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn light() -> Target {
        ("light".into(), "l1".into())
    }

    #[test]
    fn the_first_command_goes_at_once_then_the_latest_wins() {
        let mut t = Throttle::default();
        let t0 = Instant::now();
        assert!(
            t.offer(light(), json!({"dimming": {"brightness": 10}}), t0)
                .is_some()
        );
        let soon = t0 + Duration::from_millis(20);
        assert!(
            t.offer(light(), json!({"dimming": {"brightness": 20}}), soon)
                .is_none()
        );
        assert!(
            t.offer(light(), json!({"on": {"on": true}}), soon)
                .is_none()
        );
        assert!(
            t.offer(light(), json!({"dimming": {"brightness": 30}}), soon)
                .is_none()
        );
        assert!(t.due(soon).is_empty(), "not yet");
        assert_eq!(t.next_due(), Some(t0 + LIGHT_EVERY));
        let sent = t.due(t0 + LIGHT_EVERY);
        assert_eq!(
            sent,
            vec![(
                light(),
                json!({"dimming": {"brightness": 30}, "on": {"on": true}})
            )]
        );
        assert_eq!(t.next_due(), None);
    }

    #[test]
    fn groups_wait_a_second() {
        let mut t = Throttle::default();
        let g: Target = ("grouped_light".into(), "g".into());
        let t0 = Instant::now();
        assert!(
            t.offer(g.clone(), json!({"on": {"on": true}}), t0)
                .is_some()
        );
        let later = t0 + Duration::from_millis(500);
        assert!(
            t.offer(g.clone(), json!({"on": {"on": false}}), later)
                .is_none()
        );
        assert!(t.due(later).is_empty());
        assert_eq!(t.due(t0 + GROUP_EVERY).len(), 1);
    }

    #[test]
    fn targets_do_not_wait_for_each_other() {
        let mut t = Throttle::default();
        let t0 = Instant::now();
        assert!(t.offer(light(), json!({}), t0).is_some());
        assert!(
            t.offer(("light".into(), "l2".into()), json!({}), t0)
                .is_some()
        );
    }
}
