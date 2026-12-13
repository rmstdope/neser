//! Krom's RDP demos for fill and copy mode, run headless (nr-qwhh.7).
//!
//! The ROMs (`roms/n64/automated_tests/krom_rdp`, Unlicense, from
//! <https://github.com/PeterLemon/N64>) each send the RDP one command list and idle. The golden
//! frames in `golden/` are the raw frame buffers NESER draws, pinned byte for byte: the RDP's
//! framebuffer goldens, before the video interface, so these tests stay independent of the VI
//! (the VI-output goldens are in `golden.rs`). Krom's console screenshots (`<name>.png` beside
//! each ROM) are VI output and are not compared. ares is: `scripts/reference_capture/
//! compare_ares_n64.py` crops and scales an ares capture to these frames and counts the
//! differing pixels (nr-k2zh; results in the capture README). nr-qwhh.8 adds the triangle,
//! 1-cycle, combiner, blender, Z buffer and 1-cycle rectangle ROMs.
//!
//! `NESER_UPDATE_GOLDEN=1 cargo test krom_rdp` rewrites the goldens; review the diff before
//! committing them.

use crate::n64::test_system::boot_rom;
use std::path::PathBuf;

const INSTRUCTION_BUDGET: u64 = 40_000_000;
const IDLE_STEPS: u32 = 1000;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests/krom_rdp")
}

/// The raw frame buffer the ROM pointed the video interface at, as RGB: `height` rows of the
/// buffer's width. The picture the VI presents (scaling, filters) is not what these goldens pin.
fn raw_frame(n64: &crate::n64::system::N64, height: usize) -> Option<(usize, usize, Vec<u8>)> {
    let bytes_per_pixel = match n64.bus.vi.read(0x0440_0000) & 3 {
        2 => 2,
        3 => 4,
        _ => return None,
    };
    let (origin, width) = n64.bus.frame_buffer();
    let mut rgb = Vec::with_capacity(width * height * 3);
    for i in 0..width * height {
        let at = origin + i * bytes_per_pixel;
        let mut px = [0; 4];
        if !n64.bus.rdram.copy_to_be(at, &mut px[..bytes_per_pixel]) {
            return None;
        }
        if bytes_per_pixel == 4 {
            rgb.extend_from_slice(&px[..3]);
        } else {
            let v = u16::from_be_bytes([px[0], px[1]]);
            let expand = |c: u16| ((c << 3) | (c >> 2)) as u8;
            rgb.extend_from_slice(&[
                expand(v >> 11 & 31),
                expand(v >> 6 & 31),
                expand(v >> 1 & 31),
            ]);
        }
    }
    Some((width, height, rgb))
}

/// Runs `name` until it idles and returns its frame buffer as RGB.
fn frame_of_height(name: &str, height: usize) -> (usize, usize, Vec<u8>) {
    let rom = std::fs::read(dir().join(format!("{name}.N64"))).unwrap();
    frame_of_rom(&rom, height)
}

/// Runs `rom` until it idles and returns its frame buffer as RGB.
fn frame_of_rom(rom: &[u8], height: usize) -> (usize, usize, Vec<u8>) {
    let mut n64 = boot_rom(rom);
    let (mut prev, mut prev2, mut same) = (0, 0, 0);
    for _ in 0..INSTRUCTION_BUDGET {
        n64.step();
        let pc = n64.cpu.pc();
        same = if pc == prev2 { same + 1 } else { 0 };
        if same >= IDLE_STEPS {
            break;
        }
        prev2 = prev;
        prev = pc;
    }
    raw_frame(&n64, height).expect("the ROM turned the screen on")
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
    check_height(name, 240);
}

fn check_height(name: &str, rows: usize) {
    check_frame(name, frame_of_height(name, rows));
}

/// Pixels a golden frame does not pin. RDPTestCPU prints the value of DPC_CLOCK, the time the
/// console has run, which moves with every change to how long an instruction takes. The golden's pixels there are
/// stale by design: regenerating it changes them, and the box is not compared.
fn ignored(name: &str, x: usize, y: usize) -> bool {
    name == "RDPTestCPU" && (192..264).contains(&x) && (100..112).contains(&y)
}

/// Compares a frame with `golden/<name>.png`.
fn check_frame(name: &str, (width, height, rgb): (usize, usize, Vec<u8>)) {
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
        .enumerate()
        .filter(|(i, (a, b))| a != b && !ignored(name, i % width, i / width))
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

#[test]
fn fill_mode_and_1_cycle_flat_triangles_match_the_golden_frames() {
    check("FillTriangle16BPP320X240");
    check("Cycle1FillTriangle16BPP320X240");
    check("SetPrimColor16BPP");
}

#[test]
fn shaded_triangles_match_the_golden_frame() {
    check("Cycle1ShadeTriangle16BPP320X240");
}

#[test]
fn z_buffered_triangles_match_the_golden_frame() {
    check("Cycle1FillZBufferTriangle16BPP320X240");
}

#[test]
fn textured_triangles_of_every_format_match_the_golden_frames() {
    for format in ["RGBA16B", "RGBA32B", "I4B", "I8B", "IA4B", "IA8B", "IA16B"] {
        check(&format!("Cycle1TextureTriangle16BPP{format}320X240"));
    }
    check("CopyTextureTriangle16BPPRGBA16B320X240");
}

/// The seven textured triangle demos as Krom's console screenshots drew them (nr-xirz). The
/// screenshots date from 2014; PeterLemon/N64 `d032da6e71` (2017) later changed the combiner's RGB
/// `A` input from `TEXEL0` to `1`, one byte of each ROM. Putting it back makes the combiner square
/// the filtered texel. `scripts/test_compare_krom_screenshot.py` holds these goldens against the
/// screenshots.
#[test]
fn textured_triangles_with_the_screenshots_combine_mode_match_the_golden_frames() {
    const A_INPUT: usize = 0x110B;
    for format in ["RGBA16B", "RGBA32B", "I4B", "I8B", "IA4B", "IA8B", "IA16B"] {
        let name = format!("Cycle1TextureTriangle16BPP{format}320X240");
        let mut rom = std::fs::read(dir().join(format!("{name}.N64"))).unwrap();
        assert_eq!(rom[A_INPUT], 0xC1, "{name}: not the Set Combine Mode byte");
        // The header checksum is left as it is: the simulated boot does not check it.
        rom[A_INPUT] = 0x21;
        check_frame(&format!("{name}.tex0_squared"), frame_of_rom(&rom, 240));
    }
}

#[test]
fn the_combiner_and_alpha_compare_demos_match_the_golden_frames() {
    check("CombinerOverflow");
    check("AlphaCompare");
}

#[test]
fn yuv16_textured_triangles_match_the_golden_frame() {
    check("Cycle1TextureTriangle16BPPYUV16B320X240");
}

/// 640x480 is shown 1:1, so the frame buffer is compared with the console's screenshot itself
/// (nr-qwhh.27: Set Convert K4/K5 and Set Key R/GB read by the combiner; nr-cg9y: the pixel for
/// pixel match).
#[test]
fn the_long_tail_constants_demo_matches_the_console_screenshot() {
    let name = "CombinerLongTailConstants";
    let (width, height, rgb) = frame_of_height(name, 480);
    let (sw, sh, want) = read_png(&dir().join(format!("{name}.png")));
    assert_eq!((width, height), (sw, sh));
    let differing = rgb.chunks(3).zip(want.chunks(3)).filter(|(a, b)| a != b);
    assert_eq!(differing.count(), 0, "pixels differ from the screenshot");
}

/// 2-cycle mode against the console (nr-qwhh.21, tightened by nr-qwhh.28): `RDPTex0And1` draws the
/// same 8x8 texture through the 1-cycle, the 2-cycle and the 2-cycle-with-combined-colour paths,
/// magnified 4 times with point sampling. The ROM's 640x480 mode is shown by the video interface
/// 1:1, so Krom's screenshot is compared pixel for pixel: every byte must equal it, the 1-cycle
/// row's pure black texels over the coloured background included (they stay black, undithered).
/// The golden below holds the same picture today; this test is the one a regeneration cannot move.
#[test]
fn the_2_cycle_demo_matches_the_consoles_screenshot_exactly() {
    let (width, height, rgb) = frame_of_height("RDPTex0And1", 480);
    let (sw, sh, shot) = read_png(&dir().join("RDPTex0And1.png"));
    assert_eq!((width, height), (sw, sh));
    let differing = rgb.iter().zip(&shot).filter(|(a, b)| a != b).count();
    assert_eq!(differing, 0, "channels that differ from the screenshot");
}

#[test]
fn two_cycle_demos_match_the_golden_frames() {
    check_height("RDPTex0And1", 480);
}
