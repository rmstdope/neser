//! The waiting card (nr-8q1n): a Run to that has not stopped within half a second says what the
//! debugger is still waiting for, over the dimmed stop it was pressed at.
//!
//! The words and the timing are here, once for the desktop debuggers of the Game Boy and the
//! Game Boy Advance; the web's twin is `web/src/debugger/run_to_wait.ts`, and both are pinned to the
//! bead's agreed words by their tests.

use std::time::{Duration, Instant};

/// The event a Run to button waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunToEvent {
    NextFrame,
    VBlank,
    Stat,
    HBlank,
    Timer,
}

/// How long a Run to may take before the card shows, so a quick one never flashes it.
pub const CARD_DELAY: Duration = Duration::from_millis(500);

/// What the card says: the `Paused` tag while the game is paused, the title and two lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitCardWords {
    pub paused_tag: Option<&'static str>,
    pub title: String,
    pub lines: [String; 2],
}

/// The card's words for `event`, while the game runs or while it is paused.
pub fn wait_card_words(event: RunToEvent, paused: bool) -> WaitCardWords {
    let (name, until) = match event {
        RunToEvent::NextFrame => ("next frame", "the next frame"),
        RunToEvent::VBlank => ("VBlank", "the next VBlank event"),
        RunToEvent::Stat => ("STAT", "the next STAT event"),
        RunToEvent::HBlank => ("HBlank", "the next HBlank event"),
        RunToEvent::Timer => ("Timer", "the next Timer event"),
    };
    let first = if paused {
        format!("The game is paused. When it resumes, it runs on until {until} or a breakpoint.")
    } else {
        format!("The game runs on until {until} or a breakpoint.")
    };
    WaitCardWords {
        paused_tag: paused.then_some("Paused"),
        title: format!("Running to {name}…"),
        lines: [first, "Continue (F5) lets it run freely.".to_string()],
    }
}

/// A Run to on its way, since the moment it was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunToWait {
    event: RunToEvent,
    since: Instant,
}

impl RunToWait {
    pub fn begin(event: RunToEvent, now: Instant) -> Self {
        Self { event, since: now }
    }

    pub fn event(&self) -> RunToEvent {
        self.event
    }

    /// The card to show at `now`: none until half a second has passed.
    pub fn card(&self, now: Instant, paused: bool) -> Option<WaitCardWords> {
        (now.saturating_duration_since(self.since) >= CARD_DELAY)
            .then(|| wait_card_words(self.event, paused))
    }
}

/// The wait after one frame's debugger commands. A stop ends it; a Run to begun starts a new one;
/// any other command (a step, Continue, Run to next scanline) ends it; otherwise it carries on.
pub fn next_wait(
    current: Option<RunToWait>,
    begun: Option<RunToEvent>,
    other_command: bool,
    debugger_open: bool,
    now: Instant,
) -> Option<RunToWait> {
    if debugger_open {
        None
    } else if let Some(event) = begun {
        Some(RunToWait::begin(event, now))
    } else if other_command {
        None
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(title: &str, first: &str, paused: bool) -> WaitCardWords {
        WaitCardWords {
            paused_tag: paused.then_some("Paused"),
            title: title.to_string(),
            lines: [
                first.to_string(),
                "Continue (F5) lets it run freely.".to_string(),
            ],
        }
    }

    #[test]
    fn each_run_to_says_what_it_waits_for() {
        let cases = [
            (
                RunToEvent::NextFrame,
                "Running to next frame…",
                "The game runs on until the next frame or a breakpoint.",
            ),
            (
                RunToEvent::VBlank,
                "Running to VBlank…",
                "The game runs on until the next VBlank event or a breakpoint.",
            ),
            (
                RunToEvent::Stat,
                "Running to STAT…",
                "The game runs on until the next STAT event or a breakpoint.",
            ),
            (
                RunToEvent::HBlank,
                "Running to HBlank…",
                "The game runs on until the next HBlank event or a breakpoint.",
            ),
            (
                RunToEvent::Timer,
                "Running to Timer…",
                "The game runs on until the next Timer event or a breakpoint.",
            ),
        ];
        for (event, title, first) in cases {
            assert_eq!(wait_card_words(event, false), words(title, first, false));
        }
    }

    #[test]
    fn while_paused_the_card_says_so_and_keeps_its_title() {
        assert_eq!(
            wait_card_words(RunToEvent::Timer, true),
            words(
                "Running to Timer…",
                "The game is paused. When it resumes, it runs on until the next Timer event or a breakpoint.",
                true,
            )
        );
        assert_eq!(
            wait_card_words(RunToEvent::NextFrame, true),
            words(
                "Running to next frame…",
                "The game is paused. When it resumes, it runs on until the next frame or a breakpoint.",
                true,
            )
        );
    }

    #[test]
    fn the_card_waits_half_a_second() {
        let start = Instant::now();
        let wait = RunToWait::begin(RunToEvent::Stat, start);
        assert_eq!(wait.card(start + Duration::from_millis(499), false), None);
        assert_eq!(
            wait.card(start + CARD_DELAY, false),
            Some(wait_card_words(RunToEvent::Stat, false))
        );
        assert_eq!(
            wait.card(start + Duration::from_secs(3), true),
            Some(wait_card_words(RunToEvent::Stat, true))
        );
    }

    #[test]
    fn a_run_to_begins_a_wait_and_a_stop_or_another_command_ends_it() {
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let waiting = Some(RunToWait::begin(RunToEvent::Timer, start));

        let begun = next_wait(None, Some(RunToEvent::VBlank), false, false, start);
        assert_eq!(begun, Some(RunToWait::begin(RunToEvent::VBlank, start)));
        // Another Run to starts its own half second.
        assert_eq!(
            next_wait(waiting, Some(RunToEvent::Stat), false, false, later),
            Some(RunToWait::begin(RunToEvent::Stat, later))
        );
        assert_eq!(next_wait(waiting, None, false, false, later), waiting);
        assert_eq!(next_wait(waiting, None, true, false, later), None);
        assert_eq!(next_wait(waiting, None, false, true, later), None);
        // A Run to that stops at once never waits.
        assert_eq!(
            next_wait(None, Some(RunToEvent::Timer), false, true, start),
            None
        );
    }
}
