//! When an engine nobody uses is stopped, and when a private workspace ends; and the work asked of
//! a server minute by minute, for the panel's graphs.

use super::*;

pub(super) const ACTIVITY_MINUTES: usize = 60;

/// The work asked of a server minute by minute, for the last hour: what the panel's graphs show.
pub(super) struct Activity {
    since: Instant,
    /// The minute (counted from `since`) the last count went into.
    minute: u64,
    counts: [u32; ACTIVITY_MINUTES],
}

impl Activity {
    pub(super) fn new() -> Activity {
        Activity { since: Instant::now(), minute: 0, counts: [0; ACTIVITY_MINUTES] }
    }

    /// Moves on to the minute it is now, emptying the minutes that went by without work.
    pub(super) fn catch_up(&mut self, now: Instant) {
        let minute = now.saturating_duration_since(self.since).as_secs() / 60;
        let passed = minute.saturating_sub(self.minute).min(ACTIVITY_MINUTES as u64);
        for step in 1..=passed {
            self.counts[((self.minute + step) % ACTIVITY_MINUTES as u64) as usize] = 0;
        }
        self.minute = self.minute.max(minute);
    }

    pub(super) fn record(&mut self, now: Instant) {
        self.catch_up(now);
        let slot = (self.minute % ACTIVITY_MINUTES as u64) as usize;
        self.counts[slot] = self.counts[slot].saturating_add(1);
    }

    /// The counts of the last hour, the oldest first and this minute last.
    pub(super) fn last_hour(&mut self, now: Instant) -> Vec<u32> {
        self.catch_up(now);
        (1..=ACTIVITY_MINUTES as u64).map(|back| self.counts[((self.minute + back) % ACTIVITY_MINUTES as u64) as usize]).collect()
    }
}

/// How long an engine may go unused before its server stops it: with no session connected
/// (`alone`), and with sessions connected that send no request (`quiet`). `None`: never.
#[derive(Clone, Copy, Debug)]
pub(super) struct IdleLimits {
    pub(super) alone: Option<Duration>,
    pub(super) quiet: Option<Duration>,
}

impl IdleLimits {
    pub(super) fn any(self) -> bool {
        self.alone.is_some() || self.quiet.is_some()
    }

    pub(super) fn shortest(self) -> Duration {
        [self.alone, self.quiet].into_iter().flatten().min().unwrap_or(Duration::from_secs(60))
    }
}

/// What to do about an engine nobody may be using.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Idle {
    /// A session is connected or a request is in flight: the quiet time starts again.
    InUse,
    /// Leave it running; it can't be stopped for at least this long.
    NotYet(Duration),
    /// Stop it.
    Stop,
}

/// Whether to stop the engine: only a ready one, after `limit` (the one for the sessions connected,
/// see [`IdleLimits`]; `None`: never) with no request in flight (a session's to the engine, or the
/// engine's waiting on a session's answer) and no restart under way. One that is starting, failing
/// or already stopped is left to the engine loop.
pub(super) fn idle_decision(limit: Option<Duration>, state: EngineState, in_flight: usize, switching: bool, quiet: Duration) -> Idle {
    if in_flight > 0 {
        return Idle::InUse;
    }
    let Some(limit) = limit else { return Idle::InUse };
    if state != EngineState::Ready || switching {
        return Idle::NotYet(limit);
    }
    match limit.checked_sub(quiet) {
        Some(left) if !left.is_zero() => Idle::NotYet(left),
        _ => Idle::Stop,
    }
}

/// Whether to end a private workspace: after `limit` with no session in it and no request in
/// flight, once its engine is not starting (the session that opened it waits for that). One that
/// keeps failing to start ends too, between two tries.
pub(super) fn retire_decision(limit: Duration, starting: bool, sessions: usize, in_flight: usize, quiet: Duration) -> Idle {
    if sessions > 0 || in_flight > 0 {
        return Idle::InUse;
    }
    if starting {
        return Idle::NotYet(limit);
    }
    match limit.checked_sub(quiet) {
        Some(left) if !left.is_zero() => Idle::NotYet(left),
        _ => Idle::Stop,
    }
}

/// How often the idle watcher looks while it has nothing better to go by: a tenth of the limit,
/// between 20 ms and 15 s.
pub(super) fn idle_tick(limit: Duration) -> Duration {
    (limit / 10).clamp(Duration::from_millis(20), Duration::from_secs(15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_counted_minute_by_minute_for_the_last_hour() {
        let mut activity = Activity::new();
        let start = activity.since;
        let at = |secs: u64| start + Duration::from_secs(secs);
        activity.record(at(5));
        activity.record(at(50));
        activity.record(at(65));
        let hour = activity.last_hour(at(70));
        assert_eq!(hour.len(), 60);
        // This minute last, the one before it next to last.
        assert_eq!(&hour[58..], &[2, 1]);
        assert_eq!(hour.iter().sum::<u32>(), 3);

        // Minutes without work count nothing, and an hour later the old work is gone.
        assert_eq!(&activity.last_hour(at(65 + 120))[57..], &[1, 0, 0]);
        activity.record(at(65 + 3600));
        assert_eq!(activity.last_hour(at(65 + 3600)).iter().sum::<u32>(), 1);
        // Hours of silence wipe it all at once.
        assert_eq!(activity.last_hour(at(5 * 3600)).iter().sum::<u32>(), 0);
    }

    const TEN_MINUTES: Duration = Duration::from_secs(600);

    fn quiet_for(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    const LIMIT: Option<Duration> = Some(TEN_MINUTES);

    #[test]
    fn a_ready_engine_nobody_used_for_the_limit_is_stopped() {
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(600)), Idle::Stop);
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(4000)), Idle::Stop);
    }

    #[test]
    fn a_quiet_engine_is_left_running_until_the_limit() {
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(0)), Idle::NotYet(TEN_MINUTES));
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, false, quiet_for(599)), Idle::NotYet(quiet_for(1)));
    }

    #[test]
    fn a_request_in_flight_or_no_limit_keeps_it_running() {
        // A long request, or one of the engine's waiting on a session's answer (a question to the
        // person, say), which counts the same.
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 1, false, quiet_for(4000)), Idle::InUse);
        // Set to never.
        assert_eq!(idle_decision(None, EngineState::Ready, 0, false, quiet_for(4000)), Idle::InUse);
    }

    #[test]
    fn the_limit_follows_whether_sessions_are_connected() {
        let limits = IdleLimits { alone: Some(TEN_MINUTES), quiet: Some(Duration::from_secs(1800)) };
        assert_eq!(limits.shortest(), TEN_MINUTES);
        assert!(limits.any());
        assert!(!IdleLimits { alone: None, quiet: None }.any());
        // 20 minutes without a request stop an engine nobody is connected to, not one whose
        // sessions are still connected.
        assert_eq!(idle_decision(limits.alone, EngineState::Ready, 0, false, quiet_for(1200)), Idle::Stop);
        assert_eq!(idle_decision(limits.quiet, EngineState::Ready, 0, false, quiet_for(1200)), Idle::NotYet(quiet_for(600)));
    }

    #[test]
    fn only_a_ready_engine_is_stopped() {
        for state in [EngineState::Starting, EngineState::Failed, EngineState::Idle, EngineState::Stopped] {
            assert_eq!(idle_decision(LIMIT, state, 0, false, quiet_for(4000)), Idle::NotYet(TEN_MINUTES), "{state:?}");
        }
        // Nor one a library change or an update is restarting.
        assert_eq!(idle_decision(LIMIT, EngineState::Ready, 0, true, quiet_for(4000)), Idle::NotYet(TEN_MINUTES));
    }

    #[test]
    fn a_private_workspace_ends_after_the_limit_with_nobody_in_it_whatever_its_engine_does() {
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 0, quiet_for(600)), Idle::Stop);
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 0, quiet_for(599)), Idle::NotYet(quiet_for(1)));
        // A session in it, or a request under way, keeps it.
        assert_eq!(retire_decision(TEN_MINUTES, false, 1, 0, quiet_for(4000)), Idle::InUse);
        assert_eq!(retire_decision(TEN_MINUTES, false, 0, 1, quiet_for(4000)), Idle::InUse);
        // Nor while its engine starts: the session that opened it is waiting to move in.
        assert_eq!(retire_decision(TEN_MINUTES, true, 0, 0, quiet_for(4000)), Idle::NotYet(TEN_MINUTES));
    }

    #[test]
    fn the_watcher_looks_often_enough_but_not_too_often() {
        assert_eq!(idle_tick(TEN_MINUTES), Duration::from_secs(15));
        assert_eq!(idle_tick(Duration::from_secs(60)), Duration::from_secs(6));
        assert_eq!(idle_tick(Duration::from_millis(50)), Duration::from_millis(20));
    }
}
