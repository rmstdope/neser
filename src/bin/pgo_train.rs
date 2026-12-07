//! `pgo_train FRAMES ROM [FRAMES ROM]...`: runs each ROM for that many frames with no window, as
//! the desktop steps it. `scripts/build_pgo.py` records this run to optimise the release build.

use neser::platform::app_context::{AppContext, IntoSharedAppContext};
use neser::platform::rom_loader::load_console;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || !args.len().is_multiple_of(2) {
        fail("usage: pgo_train FRAMES ROM [FRAMES ROM]...");
    }
    for run in args.chunks(2) {
        let frames: u32 = run[0]
            .parse()
            .unwrap_or_else(|_| fail(&format!("{} is not a frame count", run[0])));
        let app_context = AppContext::new().into_shared();
        let mut console =
            load_console(&app_context, &run[1]).unwrap_or_else(|e| fail(&format!("{e}")));
        for _ in 0..frames {
            console.run_one_frame_discarding_audio();
        }
        println!("trained on {} for {frames} frames", run[1]);
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}
