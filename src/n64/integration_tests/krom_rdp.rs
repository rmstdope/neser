//! Krom's RDP demos for fill and copy mode, run headless (nr-qwhh.7).
//!
//! The ROMs (`roms/n64/automated_tests/krom_rdp`, Unlicense, from
//! <https://github.com/PeterLemon/N64>) each send the RDP one command list and idle. The golden
//! frames in `golden/` are the raw frame buffers NESER draws, pinned byte for byte. They are not
//! the screenshots Krom took of his console (`<name>.png` beside each ROM): those are the video
//! interface's output, which stretches the picture vertically by a line or two (the NTSC active
//! area is 237 lines, not 240) and starts it a few lines down, so they cannot be compared before
//! the video interface exists (nr-qwhh.9). Each golden was approved against its screenshot
//! instead: the picture matches column for column, and row for row once the screenshot's lines
//! are mapped back to the frame buffer's (see `roms/n64/automated_tests/krom_rdp/README.md`).
//! Only the Cycle1* ROMs (1-cycle mode) are left for nr-qwhh.8.
//!
//! `NESER_UPDATE_GOLDEN=1 cargo test krom_rdp` rewrites the goldens; review the diff before
//! committing them.

use crate::n64::headless::capture_frame;
use crate::n64::test_system::boot_rom;
use std::path::PathBuf;

const INSTRUCTION_BUDGET: u64 = 40_000_000;
const SPIN_READS: u64 = 2000;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests/krom_rdp")
}

/// Runs `name` until it waits for the next scanline and returns its frame as RGB.
fn frame_of(name: &str) -> (usize, usize, Vec<u8>) {
    let rom = std::fs::read(dir().join(format!("{name}.N64"))).unwrap();
    let mut n64 = boot_rom(&rom);
    for _ in 0..INSTRUCTION_BUDGET {
        n64.step();
        if n64.bus.vi_line_reads >= SPIN_READS {
            break;
        }
    }
    let frame = capture_frame(&n64, 240).expect("the ROM turned the screen on");
    let rgb = frame
        .rgba
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    (frame.width, frame.height, rgb)
}

fn read_png(path: &std::path::Path) -> (usize, usize, Vec<u8>) {
    let mut reader = png::Decoder::new(std::fs::File::open(path).unwrap())
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb, "{}", path.display());
    buf.truncate(info.buffer_size());
    (info.width as usize, info.height as usize, buf)
}

fn check(name: &str) {
    let (width, height, rgb) = frame_of(name);
    let golden = dir().join("golden").join(format!("{name}.png"));
    if std::env::var_os("NESER_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(&golden).unwrap()),
            width as u32,
            height as u32,
        );
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgb)
            .unwrap();
    }
    let (gw, gh, want) = read_png(&golden);
    assert_eq!((width, height), (gw, gh), "{name}: size");
    let differing = rgb
        .chunks(3)
        .zip(want.chunks(3))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "{name}: pixels differing from golden/{name}.png"
    );
}

#[test]
fn fill_rectangles_match_the_golden_frames_16_bit() {
    check("FillRectangle16BPP320X240");
}

#[test]
fn fill_rectangles_match_the_golden_frames_32_bit() {
    check("FillRectangle32BPP320X240");
}

#[test]
fn copied_texture_rectangles_match_the_golden_frame() {
    check("CopyTextureRectangle16BPPRGBA16B320X240");
}

#[test]
fn copied_texture_rectangles_through_a_palette_match_the_golden_frames() {
    check("CopyTextureRectangle16BPPTLUTRGBA8B320X240");
    check("CopyTextureRectangle16BPPTLUTRGBA4B320X240");
}

#[test]
fn the_cpu_drawn_rdp_test_matches_the_golden_frame() {
    check("RDPTestCPU");
}
