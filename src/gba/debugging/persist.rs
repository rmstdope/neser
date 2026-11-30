//! The `.debug` file beside a GBA game: its breakpoints and memory watches,
//! read when the game starts and written when the app closes.
//!
//! The format is the NES debugger's lines (`pc 0x08000124 enabled`, …) plus
//! `watch 0x03000000 32` per watch, the size in bits. Lines that are not
//! understood are skipped, so a file edited by hand never stops a game.

use std::path::Path;

use super::snapshot::{Watch, WatchSize};
use crate::platform::debugging::breakpoints::{BreakpointAddr, BreakpointList};

/// The file's text: breakpoints first, then one `watch` line per watch.
pub fn to_debug_text(breakpoints: &BreakpointList<u32>, watches: &[Watch]) -> String {
    let mut lines: Vec<String> = breakpoints.iter().map(|bp| bp.serialize()).collect();
    lines.extend(
        watches
            .iter()
            .map(|w| format!("watch 0x{:08X} {}", w.address, w.size.label())),
    );
    lines.join("\n")
}

/// Parse the file's text; lines it does not understand are skipped.
pub fn from_debug_text(text: &str) -> (BreakpointList<u32>, Vec<Watch>) {
    let watches = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().strip_prefix("watch ")?.split_whitespace();
            let address = u32::parse(parts.next()?)?;
            let size = WatchSize::from_label(parts.next()?)?;
            Some(Watch { address, size })
        })
        .collect();
    (BreakpointList::load_from_str(text), watches)
}

/// Read the file at `path`; `None` when there is none.
pub fn load(path: &Path) -> Option<(BreakpointList<u32>, Vec<Watch>)> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(from_debug_text(&text))
}

/// Write the file at `path`, or remove it when there is nothing to keep.
/// Failures are logged, never raised: closing the app must not fail on it.
pub fn save(path: &Path, breakpoints: &BreakpointList<u32>, watches: &[Watch]) {
    let result = if breakpoints.is_empty() && watches.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        std::fs::write(path, to_debug_text(breakpoints, watches) + "\n")
    };
    if let Err(err) = result {
        crate::platform::debugging::log_info(format!("Failed to write {}: {err}", path.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::debugging::snapshot::{Watch, WatchSize};
    use crate::platform::debugging::breakpoints::{BreakpointKind, BreakpointList};

    fn sample() -> (BreakpointList<u32>, Vec<Watch>) {
        let mut bps = BreakpointList::new();
        bps.add(BreakpointKind::Pc(0x0800_0124));
        bps.add(BreakpointKind::WriteAddress(0x0300_0010));
        bps.add(BreakpointKind::Cycle(1000));
        bps.add(BreakpointKind::Frame(61));
        bps.disable(1);
        let watches = vec![
            Watch {
                address: 0x0300_0000,
                size: WatchSize::Word,
            },
            Watch {
                address: 0x0400_0130,
                size: WatchSize::Half,
            },
            Watch {
                address: 0x0200_0001,
                size: WatchSize::Byte,
            },
        ];
        (bps, watches)
    }

    #[test]
    fn debug_file_round_trips_breakpoints_and_sized_watches() {
        let (bps, watches) = sample();
        let text = to_debug_text(&bps, &watches);
        assert!(text.contains("pc 0x08000124 enabled"));
        assert!(text.contains("write 0x03000010 disabled"));
        assert!(text.contains("watch 0x03000000 32"));
        let (read_bps, read_watches) = from_debug_text(&text);
        assert_eq!(read_bps, bps);
        assert_eq!(read_watches, watches);
    }

    #[test]
    fn unknown_and_broken_lines_are_skipped() {
        let (bps, watches) = from_debug_text(
            "# notes\nwatch 0x03000000 12\nwatch nonsense\nbogus line\nwatch 0x02000000 16\n",
        );
        assert!(bps.is_empty());
        assert_eq!(
            watches,
            vec![Watch {
                address: 0x0200_0000,
                size: WatchSize::Half
            }]
        );
    }

    #[test]
    fn saving_writes_beside_the_game_and_loading_brings_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.debug");
        let (bps, watches) = sample();
        save(&path, &bps, &watches);
        assert_eq!(load(&path), Some((bps, watches)));
    }

    #[test]
    fn saving_nothing_removes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.debug");
        std::fs::write(&path, "pc 0x08000000 enabled\n").unwrap();
        save(&path, &BreakpointList::new(), &[]);
        assert!(!path.exists());
        assert_eq!(load(&path), None);
    }
}
