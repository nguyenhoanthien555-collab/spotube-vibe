use std::time::{Duration, Instant};

const FADE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy)]
pub struct SleepDeadline(Instant);

impl SleepDeadline {
    pub fn from_minutes(minutes: u32, now: Instant) -> Option<Self> {
        (1..=360).contains(&minutes).then(|| Self(now + Duration::from_secs(u64::from(minutes) * 60)))
    }

    pub fn remaining(self, now: Instant) -> Duration {
        self.0.saturating_duration_since(now)
    }

    pub fn volume_ratio(self, now: Instant) -> f32 {
        (self.remaining(now).as_secs_f32() / FADE.as_secs_f32()).min(1.0)
    }

    pub fn next_check(self, now: Instant) -> Duration {
        let remaining = self.remaining(now);
        if remaining > FADE {
            remaining - FADE
        } else {
            remaining.min(Duration::from_millis(200))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_only_during_the_last_eight_seconds() {
        let now = Instant::now();
        let deadline = SleepDeadline::from_minutes(1, now).unwrap();
        assert_eq!(deadline.next_check(now), Duration::from_secs(52));
        assert_eq!(deadline.volume_ratio(now + Duration::from_secs(51)), 1.0);
        assert_eq!(deadline.volume_ratio(now + Duration::from_secs(56)), 0.5);
        assert_eq!(deadline.next_check(now + Duration::from_millis(59_950)), Duration::from_millis(50));
        assert!(deadline.remaining(now + Duration::from_secs(61)).is_zero());
    }

    #[test]
    fn validates_custom_minutes() {
        let now = Instant::now();
        assert!(SleepDeadline::from_minutes(0, now).is_none());
        assert!(SleepDeadline::from_minutes(360, now).is_some());
        assert!(SleepDeadline::from_minutes(361, now).is_none());
    }
}
