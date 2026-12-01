//! Running the SNES debugger windows headless in tests: draw frames, read the
//! words drawn and where, and press a button by its words.

use crate::platform::debugging::run_to_wait::tests::drawn_texts;

/// One frame of `draw` on a 1280 x 900 screen with `events`: what it
/// returned and every text drawn, with its rectangle.
pub fn frame<A>(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: &mut impl FnMut(&mut egui::Ui) -> A,
) -> (A, Vec<(String, egui::Rect)>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 900.0),
        )),
        events,
        ..Default::default()
    };
    let mut result = None;
    let out = ctx.run_ui(input, |ui| result = Some(draw(ui)));
    (result.expect("drawn"), drawn_texts(&out))
}

/// The words drawn in a settled frame (the first sizes the windows).
pub fn texts<A>(draw: &mut impl FnMut(&mut egui::Ui) -> A) -> (A, Vec<(String, egui::Rect)>) {
    let ctx = egui::Context::default();
    frame(&ctx, vec![], draw);
    frame(&ctx, vec![], draw)
}

/// Press and release the text `label` with the mouse; what `draw` returned
/// on the release frame.
pub fn click<A>(draw: &mut impl FnMut(&mut egui::Ui) -> A, label: &str) -> A {
    let ctx = egui::Context::default();
    // A window that can move and resize settles over a few frames.
    for _ in 0..3 {
        frame(&ctx, vec![], draw);
    }
    let (_, drawn) = frame(&ctx, vec![], draw);
    let pos = drawn
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("{label} is not drawn"))
        .1
        .center();
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    frame(&ctx, vec![egui::Event::PointerMoved(pos)], draw);
    frame(&ctx, vec![press(true)], draw);
    frame(&ctx, vec![press(false)], draw).0
}
