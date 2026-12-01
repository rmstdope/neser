//! The `.debug` file beside an SNES game: both processors' breakpoints and
//! memory watches, read when the game starts and written when the app closes.
//!
//! The 65816's lines are the GBA debugger's (`pc 0x00008124 enabled`,
//! `watch 0x007E0010 16`); the SPC700's are the same lines after `spc `
//! (`spc pc 0x0813 enabled`, `spc watch 0x00F5 8`, nr-hhfy.5). Lines that are
//! not understood are skipped, so a build without the SPC700 debugger reads
//! the file and keeps its 65816 part, and a file edited by hand never stops a
//! game.

use std::path::Path;

use crate::gba::debugging::persist as cpu_persist;
use crate::gba::debugging::snapshot::{Watch, WatchSize};
use crate::platform::debugging::breakpoints::{BreakpointAddr, BreakpointList};

const SPC_PREFIX: &str = "spc ";

/// Everything the file keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnesDebugFile {
    pub cpu_breakpoints: BreakpointList<u32>,
    pub cpu_watches: Vec<Watch>,
    pub spc_breakpoints: BreakpointList<u16>,
    pub spc_watches: Vec<Watch>,
}

impl SnesDebugFile {
    fn is_empty(&self) -> bool {
        self.cpu_breakpoints.is_empty()
            && self.cpu_watches.is_empty()
            && self.spc_breakpoints.is_empty()
            && self.spc_watches.is_empty()
    }
}

/// The file's text: the 65816's lines, then the SPC700's.
pub fn to_debug_text(file: &SnesDebugFile) -> String {
    let mut lines = vec![cpu_persist::to_debug_text(
        &file.cpu_breakpoints,
        &file.cpu_watches,
    )];
    lines.retain(|text| !text.is_empty());
    lines.extend(
        file.spc_breakpoints
            .iter()
            .map(|bp| format!("{SPC_PREFIX}{}", bp.serialize())),
    );
    lines.extend(file.spc_watches.iter().map(|w| {
        format!(
            "{SPC_PREFIX}watch 0x{:04X} {}",
            w.address & 0xFFFF,
            w.size.label()
        )
    }));
    lines.join("\n")
}

/// Parse the file's text; lines it does not understand are skipped.
pub fn from_debug_text(text: &str) -> SnesDebugFile {
    let (cpu_breakpoints, cpu_watches) = cpu_persist::from_debug_text(text);
    let spc_lines: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(SPC_PREFIX))
        .collect();
    let spc_watches = spc_lines
        .iter()
        .filter_map(|line| {
            let mut parts = line.strip_prefix("watch ")?.split_whitespace();
            let address = u16::parse(parts.next()?)?;
            let size = WatchSize::from_label(parts.next()?)?;
            Some(Watch {
                address: u32::from(address),
                size,
            })
        })
        .collect();
    SnesDebugFile {
        cpu_breakpoints,
        cpu_watches,
        spc_breakpoints: BreakpointList::load_from_str(&spc_lines.join("\n")),
        spc_watches,
    }
}

/// Read the file at `path`; `None` when there is none.
pub fn load(path: &Path) -> Option<SnesDebugFile> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(from_debug_text(&text))
}

/// Write the file at `path`, or remove it when there is nothing to keep.
/// Failures are logged, never raised: closing the app must not fail on it.
pub fn save(path: &Path, file: &SnesDebugFile) {
    let result = if file.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        std::fs::write(path, to_debug_text(file) + "\n")
    };
    if let Err(err) = result {
        crate::platform::debugging::log_info(format!("Failed to write {}: {err}", path.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::debugging::breakpoints::BreakpointKind;

    fn both() -> SnesDebugFile {
        let mut file = SnesDebugFile::default();
        file.cpu_breakpoints.add(BreakpointKind::Pc(0x00_8124));
        file.cpu_watches.push(Watch {
            address: 0x7E_0010,
            size: WatchSize::Half,
        });
        file.spc_breakpoints.add(BreakpointKind::Pc(0x0813));
        file.spc_breakpoints
            .add(BreakpointKind::WriteAddress(0x00F5));
        file.spc_breakpoints.disable(1);
        file.spc_breakpoints.add(BreakpointKind::Cycle(1_048_576));
        file.spc_breakpoints.add(BreakpointKind::Frame(60));
        file.spc_watches.push(Watch {
            address: 0x00F5,
            size: WatchSize::Byte,
        });
        file
    }

    #[test]
    fn the_spc700_lines_follow_the_65816_lines_after_spc() {
        assert_eq!(
            to_debug_text(&both()),
            "pc 0x00008124 enabled\n\
             watch 0x007E0010 16\n\
             spc pc 0x0813 enabled\n\
             spc write 0x00F5 disabled\n\
             spc cycle 1048576 enabled\n\
             spc frame 60 enabled\n\
             spc watch 0x00F5 8"
        );
    }

    #[test]
    fn the_text_reads_back_as_written() {
        assert_eq!(from_debug_text(&to_debug_text(&both())), both());
    }

    #[test]
    fn a_file_without_spc700_lines_still_reads() {
        let file = from_debug_text("pc 0x00008124 enabled\nwatch 0x007E0010 16\n");
        assert_eq!(file.cpu_breakpoints.len(), 1);
        assert_eq!(file.cpu_watches.len(), 1);
        assert!(file.spc_breakpoints.is_empty() && file.spc_watches.is_empty());
    }

    #[test]
    fn the_65816_part_never_takes_an_spc700_line() {
        let (cpu, watches) = cpu_persist::from_debug_text(&to_debug_text(&both()));
        assert_eq!(cpu.len(), 1);
        assert_eq!(watches.len(), 1);
    }

    #[test]
    fn saving_nothing_removes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.debug");
        save(&path, &both());
        assert_eq!(load(&path), Some(both()));
        save(&path, &SnesDebugFile::default());
        assert!(!path.exists());
        assert_eq!(load(&path), None);
    }
}
