//! The waiting card (nr-8q1n): a Run to that has not stopped within half a second says what the
//! debugger is still waiting for, over the dimmed stop it was pressed at.
//!
//! The words and the timing are here, once for the desktop debuggers of the Game Boy, the
//! Game Boy Advance and the Super Nintendo. The web takes the title and first line from here through
//! `wasm::run_to_wait_words` and writes only its own last line;
//! it differs, since the browser's Continue became Pause there (nr-fqll). Each side's
//! tests pin its own agreed words.

use std::time::{Duration, Instant};

/// The event a Run to button waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunToEvent {
    NextFrame,
    VBlank,
    Stat,
    HBlank,
    Timer,
    /// The Super Nintendo's H/V timer interrupt.
    Irq,
    /// The Super Nintendo's Run to next scanline. Only the web draws a card for it.
    Scanline,
}

impl RunToEvent {
    /// The event the web debugger names `key`, as its Run to buttons do.
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "frame" => Self::NextFrame,
            "scanline" => Self::Scanline,
            "vblank" => Self::VBlank,
            "stat" => Self::Stat,
            "hblank" => Self::HBlank,
            "timer" => Self::Timer,
            "irq" => Self::Irq,
            _ => return None,
        })
    }
}

/// How long a Run to may take before the card shows, so a quick one never flashes it.
pub const CARD_DELAY: Duration = Duration::from_millis(500);

/// What the card says: the `Paused` tag while the game is paused, the title and two lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitCardWords {
    pub paused_tag: Option<&'static str>,
    pub title: String,
    pub lines: [String; 2],
    /// The first line says why the run cannot stop, and is drawn in amber.
    pub amber_first: bool,
}

/// A Run to IRQ's first line while the game has the timer interrupt turned off.
const IRQ_TIMER_OFF: &str = "The game has the H/V timer interrupt turned off ($4200), so there is \
                             no IRQ to stop at until it turns it on.";

/// The card's words for `event`, while the game runs or while it is paused.
pub fn wait_card_words(event: RunToEvent, paused: bool) -> WaitCardWords {
    let (name, until) = match event {
        RunToEvent::NextFrame => ("next frame", "the next frame"),
        RunToEvent::VBlank => ("VBlank", "the next VBlank event"),
        RunToEvent::Stat => ("STAT", "the next STAT event"),
        RunToEvent::HBlank => ("HBlank", "the next HBlank event"),
        RunToEvent::Timer => ("Timer", "the next Timer event"),
        RunToEvent::Irq => ("IRQ", "the next IRQ event"),
        RunToEvent::Scanline => ("next scanline", "the next scanline"),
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
        amber_first: false,
    }
}

/// The card's words with a Run to IRQ's first line replaced while the game has the timer
/// interrupt turned off.
pub fn card_words(event: RunToEvent, paused: bool, irq_timer_off: bool) -> WaitCardWords {
    let mut words = wait_card_words(event, paused);
    if irq_timer_off && event == RunToEvent::Irq {
        words.lines[0] = IRQ_TIMER_OFF.to_string();
        words.amber_first = true;
    }
    words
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

    /// The card to show at `now`: none until half a second has passed. While the
    /// game has the timer interrupt turned off, a Run to IRQ says so instead.
    pub fn card(&self, now: Instant, paused: bool, irq_timer_off: bool) -> Option<WaitCardWords> {
        (now.saturating_duration_since(self.since) >= CARD_DELAY)
            .then(|| card_words(self.event, paused, irq_timer_off))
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

/// The card as a debugger window draws it: its words, and the rects of any open PPU viewer, which
/// is dimmed with the stop under it.
#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq)]
pub struct WaitCard {
    pub words: WaitCardWords,
    pub dim_also: Vec<egui::Rect>,
}

/// The dimming under a waiting card: the panel's own blue at 65 %, so what is
/// under it shows at 35 %, as on the web.
#[cfg(feature = "native")]
pub const WAIT_DIM: egui::Color32 = egui::Color32::from_rgba_premultiplied(6, 10, 16, 166);

/// Dim `lower` (everything under the window's button rows) and `card.dim_also`, and paint the card
/// in the middle of `lower`: no wider than 380 points nor than `lower` less 16, its words wrapped.
/// Paint only, on a layer above every window: nothing on it can be focused or pressed.
#[cfg(feature = "native")]
pub fn draw_wait_card(ctx: &egui::Context, lower: egui::Rect, card: &WaitCard) {
    use egui::{Color32, FontId, Stroke, StrokeKind, pos2, vec2};

    const MAX_WIDTH: f32 = 380.0;
    const MARGIN: f32 = 8.0;
    const PADDING: egui::Vec2 = vec2(14.0, 12.0);
    const GAP: f32 = 4.0;
    const FILL: Color32 = Color32::from_rgb(0x14, 0x24, 0x3a);
    const BORDER: Color32 = Color32::from_rgb(0x7f, 0xb0, 0xe3);
    const TITLE: Color32 = Color32::from_rgb(0xb9, 0xdc, 0xff);
    const TEXT: Color32 = Color32::from_rgb(0xc9, 0xd6, 0xe6);
    const AMBER: Color32 = Color32::from_rgb(0xf5, 0xd4, 0x9a);
    const AMBER_FILL: Color32 = Color32::from_rgba_premultiplied(51, 40, 21, 56);
    const AMBER_BORDER: Color32 = Color32::from_rgba_premultiplied(140, 109, 57, 153);

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("run_to_wait_card"),
    ));
    for rect in std::iter::once(&lower).chain(&card.dim_also) {
        painter.rect_filled(*rect, 0.0, WAIT_DIM);
    }

    let width = (lower.width() - 2.0 * MARGIN).clamp(0.0, MAX_WIDTH);
    let wrap = (width - 2.0 * PADDING.x).max(1.0);
    let body = FontId::proportional(13.0);
    let words = &card.words;
    let tag = words
        .paused_tag
        .map(|tag| painter.layout_no_wrap(tag.to_string(), FontId::proportional(11.0), AMBER));
    let title = painter.layout(words.title.clone(), FontId::proportional(15.0), TITLE, wrap);
    let lines: Vec<_> = words
        .lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let colour = if i == 0 && words.amber_first {
                AMBER
            } else {
                TEXT
            };
            painter.layout(line.clone(), body.clone(), colour, wrap)
        })
        .collect();

    let tag_height = tag.as_ref().map_or(0.0, |g| g.size().y + 4.0 + 2.0 * GAP);
    let height = 2.0 * PADDING.y
        + tag_height
        + title.size().y
        + lines.iter().map(|g| GAP + g.size().y).sum::<f32>()
        + GAP;
    let rect = egui::Rect::from_center_size(lower.center(), vec2(width, height));
    painter.rect(
        rect,
        6.0,
        FILL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );

    let left = rect.left() + PADDING.x;
    let mut y = rect.top() + PADDING.y;
    if let Some(tag) = tag {
        let chip = egui::Rect::from_min_size(pos2(left, y), tag.size() + vec2(12.0, 4.0));
        painter.rect(
            chip,
            3.0,
            AMBER_FILL,
            Stroke::new(1.0_f32, AMBER_BORDER),
            StrokeKind::Inside,
        );
        painter.galley(pos2(left + 6.0, y + 2.0), tag, AMBER);
        y = chip.bottom() + 2.0 * GAP;
    }
    let title_height = title.size().y;
    painter.galley(pos2(left, y), title, TITLE);
    y += title_height + GAP;
    for line in lines {
        y += GAP;
        let line_height = line.size().y;
        painter.galley(pos2(left, y), line, TEXT);
        y += line_height;
    }
}

#[cfg(all(test, feature = "native"))]
pub(crate) mod tests {
    use super::*;

    fn words(title: &str, first: &str, paused: bool) -> WaitCardWords {
        WaitCardWords {
            paused_tag: paused.then_some("Paused"),
            amber_first: false,
            title: title.to_string(),
            lines: [
                first.to_string(),
                "Continue (F5) lets it run freely.".to_string(),
            ],
        }
    }

    /// Every text drawn in one frame, with where it was drawn.
    pub(crate) fn drawn_texts(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        fn collect(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        output
            .shapes
            .iter()
            .for_each(|c| collect(&c.shape, &mut out));
        out
    }

    fn draw(screen: egui::Vec2, lower: egui::Rect, paused: bool) -> Vec<(String, egui::Rect)> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            ..Default::default()
        };
        let card = WaitCard {
            words: wait_card_words(RunToEvent::Timer, paused),
            dim_also: Vec::new(),
        };
        let out = ctx.run_ui(input, |ui| draw_wait_card(ui.ctx(), lower, &card));
        drawn_texts(&out)
    }

    #[test]
    fn the_card_is_drawn_in_the_middle_of_the_dimmed_area() {
        let lower = egui::Rect::from_min_max(egui::pos2(10.0, 120.0), egui::pos2(1270.0, 890.0));
        let texts = draw(egui::vec2(1280.0, 900.0), lower, false);
        let words: Vec<_> = texts.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            words,
            [
                "Running to Timer…",
                "The game runs on until the next Timer event or a breakpoint.",
                "Continue (F5) lets it run freely.",
            ]
        );
        let span = texts
            .iter()
            .fold(egui::Rect::NOTHING, |acc, (_, r)| acc.union(*r));
        assert!(span.width() <= 380.0, "never wider than 380: {span:?}");
        assert!(
            (span.center().x - lower.center().x).abs() < 40.0,
            "centred: {span:?}"
        );
        assert!(lower.contains_rect(span));
    }

    #[test]
    fn a_paused_card_carries_the_paused_tag_above_its_title() {
        let lower = egui::Rect::from_min_max(egui::pos2(10.0, 120.0), egui::pos2(1270.0, 890.0));
        let texts = draw(egui::vec2(1280.0, 900.0), lower, true);
        assert_eq!(texts[0].0, "Paused");
        assert_eq!(texts[1].0, "Running to Timer…");
        assert!(texts[0].1.bottom() <= texts[1].1.top());
    }

    #[test]
    fn in_a_narrow_window_the_card_narrows_and_wraps() {
        let lower = egui::Rect::from_min_max(egui::pos2(10.0, 120.0), egui::pos2(250.0, 890.0));
        let texts = draw(egui::vec2(260.0, 900.0), lower, false);
        for (text, rect) in &texts {
            assert!(
                rect.left() >= lower.left() + 8.0 - 0.5
                    && rect.right() <= lower.right() - 8.0 + 0.5,
                "{text} stays inside the window: {rect:?}"
            );
        }
        let first = &texts[1];
        assert!(
            first.1.height() > texts[2].1.height(),
            "the long line wraps"
        );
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
            (
                RunToEvent::Irq,
                "Running to IRQ…",
                "The game runs on until the next IRQ event or a breakpoint.",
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

    const TIMER_OFF: &str = "The game has the H/V timer interrupt turned off ($4200), so there is \
                             no IRQ to stop at until it turns it on.";

    #[test]
    fn with_the_timer_off_a_run_to_irq_says_why_running_and_paused() {
        let start = Instant::now();
        let wait = RunToWait::begin(RunToEvent::Irq, start);
        let later = start + CARD_DELAY;
        for paused in [false, true] {
            let mut expected = words("Running to IRQ…", TIMER_OFF, paused);
            expected.amber_first = true;
            assert_eq!(wait.card(later, paused, true), Some(expected));
            // Turned on again, the card goes back to the usual words.
            assert_eq!(
                wait.card(later, paused, false),
                Some(wait_card_words(RunToEvent::Irq, paused))
            );
        }
    }

    #[test]
    fn the_web_names_its_run_tos_by_key() {
        let keys = [
            ("frame", RunToEvent::NextFrame),
            ("scanline", RunToEvent::Scanline),
            ("vblank", RunToEvent::VBlank),
            ("stat", RunToEvent::Stat),
            ("hblank", RunToEvent::HBlank),
            ("timer", RunToEvent::Timer),
            ("irq", RunToEvent::Irq),
        ];
        for (key, event) in keys {
            assert_eq!(RunToEvent::from_key(key), Some(event));
        }
        assert_eq!(RunToEvent::from_key("nonsense"), None);
    }

    #[test]
    fn a_run_to_next_scanline_says_what_it_waits_for() {
        let words = wait_card_words(RunToEvent::Scanline, false);
        assert_eq!(words.title, "Running to next scanline…");
        assert_eq!(
            words.lines[0],
            "The game runs on until the next scanline or a breakpoint."
        );
    }

    #[test]
    fn card_words_apply_the_timer_off_line_to_irq_only() {
        let off = card_words(RunToEvent::Irq, false, true);
        assert_eq!(off.lines[0], TIMER_OFF);
        assert!(off.amber_first);
        assert_eq!(
            card_words(RunToEvent::Irq, false, false),
            wait_card_words(RunToEvent::Irq, false)
        );
        assert_eq!(
            card_words(RunToEvent::Timer, true, true),
            wait_card_words(RunToEvent::Timer, true)
        );
    }

    #[test]
    fn the_timer_setting_changes_no_other_run_to() {
        let start = Instant::now();
        let wait = RunToWait::begin(RunToEvent::VBlank, start);
        assert_eq!(
            wait.card(start + CARD_DELAY, false, true),
            Some(wait_card_words(RunToEvent::VBlank, false))
        );
    }

    #[test]
    fn the_timer_off_line_is_drawn_in_amber() {
        let lower = egui::Rect::from_min_max(egui::pos2(10.0, 120.0), egui::pos2(1270.0, 890.0));
        let first_line_colour = |irq_timer_off| {
            let ctx = egui::Context::default();
            let start = Instant::now();
            let words = RunToWait::begin(RunToEvent::Irq, start)
                .card(start + CARD_DELAY, false, irq_timer_off)
                .expect("due");
            let first = words.lines[0].clone();
            let card = WaitCard {
                words,
                dim_also: Vec::new(),
            };
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_wait_card(ui.ctx(), lower, &card)
            });
            out.shapes
                .iter()
                .find_map(|c| match &c.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == first => {
                        Some(t.galley.job.sections[0].format.color)
                    }
                    _ => None,
                })
                .expect("the first line is drawn")
        };
        assert_eq!(
            first_line_colour(true),
            egui::Color32::from_rgb(0xf5, 0xd4, 0x9a)
        );
        assert_ne!(first_line_colour(false), first_line_colour(true));
    }

    #[test]
    fn the_card_waits_half_a_second() {
        let start = Instant::now();
        let wait = RunToWait::begin(RunToEvent::Stat, start);
        assert_eq!(
            wait.card(start + Duration::from_millis(499), false, false),
            None
        );
        assert_eq!(
            wait.card(start + CARD_DELAY, false, false),
            Some(wait_card_words(RunToEvent::Stat, false))
        );
        assert_eq!(
            wait.card(start + Duration::from_secs(3), true, false),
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
