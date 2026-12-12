//! Golden frames: what the video interface outputs for Krom's test ROMs (nr-qwhh.9, nr-k2zh, nr-l6u1, nr-8rpx).
//!
//! These are the VI-output goldens: each ROM is run to its idle loop and the picture the VI
//! presents (the whole 640-pixel raster with the VI's filters applied, `Vi::scan_out`) is compared,
//! pixel for pixel, with a PNG in `roms/n64/automated_tests/golden/`. Twelve of the thirteen PNGs are
//! captures from ares at frame 300 (recipe: `scripts/reference_capture/README.md`, "ares (N64)")
//! and match NESER with 0 px difference. The thirteenth, ExceptionSyscall, is NESER's own capture: the
//! ROM prints the CP0 registers, and ares starts them at other values than the ROM's PASS rows
//! expect (ErrorEPC 0 and Status 0x34000000 against 0xFFFFFFFF and 0x241000E0), so its picture
//! differs in the text, not in the VI (nr-k2zh notes). The RDP's own goldens are not these: they
//! pin the raw frame buffer, before the VI (`krom_rdp.rs`).
//!
//! The CPUTest ROMs' PASS rows (checked by the Krom suites beside this one) vouch for their
//! content. The FrameBuffer ROMs' 32 bpp picture is four copies of one image because the ROM's
//! own `Image.bin` is tiled so. Set `NESER_UPDATE_GOLDENS=1` to write them anew after a deliberate
//! change, and look at the result; `NESER_ACTUAL_DIR=<dir>` writes what NESER shows beside it.

use crate::n64::vi::Frame;
use std::path::PathBuf;

const INSTRUCTION_BUDGET: u64 = 100_000_000;
const IDLE_STEPS: u32 = 1000;
/// Vertical retraces run after the idle loop, so a DMA started just before it has landed.
const SETTLE_FRAMES: u64 = 4;
/// The 640x480 ROMs flip Y_SCALE's offset (0x200 or 0) on every retrace, to show the two fields
/// of an interlaced picture although V_TOTAL says progressive. Which of the two states ares's
/// frame 300 shows differs per ROM; these tests settle one retrace less, to the state ares shows.
const ODD_STATE: u64 = SETTLE_FRAMES - 1;

fn roms() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests")
}

fn capture(rom: &str, settle: u64) -> Frame {
    let path = roms().join(rom);
    let image = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut n64 = crate::n64::test_system::boot_rom(&image);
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
    // A ROM can go idle with a PI DMA of its picture still in flight: run on a few retraces.
    let target = n64.bus.vi.frames() + settle;
    while n64.bus.vi.frames() < target {
        n64.step();
    }
    n64.frame().expect("the ROM turned the video interface on")
}

fn write_png(path: &std::path::Path, frame: &Frame) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&frame.rgba).unwrap();
}

fn read_png(path: &std::path::Path) -> Frame {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut rgba).unwrap();
    rgba.truncate(info.buffer_size());
    if info.color_type == png::ColorType::Rgb {
        // ares writes RGB; the picture has no alpha.
        rgba = rgba
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
    }
    Frame {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
    }
}

fn check(rom: &str, golden: &str, settle: u64) {
    let frame = capture(rom, settle);
    let path = roms().join("golden").join(golden);
    if std::env::var_os("NESER_UPDATE_GOLDENS").is_some() {
        write_png(&path, &frame);
        return;
    }
    let want = read_png(&path);
    if let Some(dir) = std::env::var_os("NESER_ACTUAL_DIR") {
        write_png(&PathBuf::from(dir).join(golden), &frame);
    }
    assert_eq!(
        (frame.width, frame.height),
        (want.width, want.height),
        "{rom}: picture size"
    );
    let differing = frame
        .rgba
        .chunks(4)
        .zip(want.rgba.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "{rom}: pixels differing from {golden}");
}

#[test]
fn cpuadd_matches_its_golden_frame() {
    check("krom_cputest/CPUADD.N64", "CPUADD.png", ODD_STATE);
}

#[test]
fn a_cp0_exception_rom_matches_its_golden_frame() {
    check(
        "krom_cputest_cp0/ExceptionSyscall.n64",
        "ExceptionSyscall.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn a_cp1_rom_matches_its_golden_frame() {
    // With the line fills' cycles (nr-99pa.10.3) this ROM goes idle a retrace later in the
    // flip, so it settles the whole `SETTLE_FRAMES` to the field ares shows.
    check("krom_cputest_cp1/CP1ADD.N64", "CP1ADD.png", SETTLE_FRAMES);
}

// Krom's SetScreen and FrameBuffer ROMs, the suites the research skill names for the VI
// (`roms/n64/automated_tests/krom_video/README.md`).

#[test]
fn set_screen_ntsc_matches_its_golden_frame() {
    check(
        "krom_video/SetScreenNTSC.N64",
        "SetScreenNTSC.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn set_screen_pal_matches_its_golden_frame() {
    check(
        "krom_video/SetScreenPAL.N64",
        "SetScreenPAL.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn frame_buffer_cpu_16bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferCPU16BPP320X240.N64",
        "FrameBufferCPU16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn frame_buffer_dma_16bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferDMA16BPP320X240.N64",
        "FrameBufferDMA16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn frame_buffer_cpu_32bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferCPU32BPP640X480.N64",
        "FrameBufferCPU32BPP640X480.png",
        ODD_STATE,
    );
}

#[test]
fn frame_buffer_dma_32bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferDMA32BPP640X480.N64",
        "FrameBufferDMA32BPP640X480.png",
        SETTLE_FRAMES,
    );
}

// Krom RDP ROMs whose 16 bpp edges the VI anti-aliases from the RDP's hidden coverage bits
// (nr-l6u1, nr-8rpx). The goldens are ares captures at frame 300.

#[test]
fn cycle1_fill_triangle_edges_match_ares() {
    check(
        "krom_rdp/Cycle1FillTriangle16BPP320X240.N64",
        "Cycle1FillTriangle16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn cycle1_fill_z_buffer_triangle_edges_match_ares() {
    check(
        "krom_rdp/Cycle1FillZBufferTriangle16BPP320X240.N64",
        "Cycle1FillZBufferTriangle16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn fill_rectangle_16bpp_edges_match_ares() {
    check(
        "krom_rdp/FillRectangle16BPP320X240.N64",
        "FillRectangle16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

#[test]
fn cycle1_shade_triangle_edges_match_ares() {
    check(
        "krom_rdp/Cycle1ShadeTriangle16BPP320X240.N64",
        "Cycle1ShadeTriangle16BPP320X240.png",
        SETTLE_FRAMES,
    );
}

/// The CPU- and DMA-drawn frame buffers hold the same picture, so the two must show the same frame.
fn assert_same_picture(a: (&str, u64), b: (&str, u64)) {
    let (a, b) = (capture(a.0, a.1), capture(b.0, b.1));
    assert_eq!((a.width, a.height), (b.width, b.height), "picture size");
    assert!(a.rgba == b.rgba, "CPU and DMA pictures differ");
}

#[test]
fn the_cpu_and_dma_16bpp_pictures_are_the_same() {
    assert_same_picture(
        ("krom_video/FrameBufferCPU16BPP320X240.N64", SETTLE_FRAMES),
        ("krom_video/FrameBufferDMA16BPP320X240.N64", SETTLE_FRAMES),
    );
}

#[test]
fn the_cpu_and_dma_32bpp_pictures_are_the_same() {
    assert_same_picture(
        ("krom_video/FrameBufferCPU32BPP640X480.N64", ODD_STATE),
        ("krom_video/FrameBufferDMA32BPP640X480.N64", SETTLE_FRAMES),
    );
}

/// CPUADD through the console as the page runs it: its table is drawn in two halves that alternate
/// every field (both on the odd raster rows, told apart by Y_SCALE's offset). Joined (the default),
/// the screen is steady at 640x480: its odd rows are the golden's half, with both dashed
/// separators, and its even rows are the other half's (nr-w1pc).
#[test]
fn cpuadd_shows_both_halves_joined_and_steady() {
    use crate::platform::emulator::Emulator;
    let mut console = cpuadd_on_the_console();
    let want = read_png(&roms().join("golden/CPUADD.png"));
    assert_eq!((want.width, want.height), (640, 480));
    let mut shown = Vec::new();
    let mut lit_rows = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        next_field(&mut console);
        assert_eq!(
            (console.screen_width(), console.screen_height()),
            (640, 480)
        );
        let vi = &console.machine().unwrap().bus.vi;
        let place = vi.serrated_field_place().expect("CPUADD is serrated");
        let frame = console.vi_frame_for_test().unwrap();
        lit_rows[place] = (0..240)
            .map(|k| rgb_row(&frame.rgba, 2 * k + 1))
            .collect::<Vec<_>>();
        shown.push(console.screen_snapshot());
    }
    assert_eq!(shown[0], shown[1], "CPUADD: the joined picture is steady");
    for y in 0..480 {
        let row = &shown[1][y * 640 * 3..(y + 1) * 640 * 3];
        assert_eq!(
            row,
            lit_rows[y % 2][y / 2].as_slice(),
            "row {y}: its half's row"
        );
        if y % 2 == 1 {
            assert_eq!(
                row,
                rgb_row(&want.rgba, y).as_slice(),
                "row {y}: the golden's row"
            );
        }
    }
}

/// With joining off, each half is shown alone as it comes: CPUADD flickers between them, and one
/// of the two is the golden's half with each row doubled.
#[test]
fn cpuadd_with_join_halves_off_alternates_between_its_halves() {
    use crate::platform::emulator::Emulator;
    let mut console = cpuadd_on_the_console();
    console.set_join_halves(false);
    let want = read_png(&roms().join("golden/CPUADD.png"));
    let golden_doubled: Vec<u8> = (0..480).flat_map(|y| rgb_row(&want.rgba, y | 1)).collect();
    let mut shown = Vec::new();
    for _ in 0..2 {
        next_field(&mut console);
        shown.push(console.screen_snapshot());
    }
    assert_ne!(shown[0], shown[1], "the halves alternate");
    assert!(
        shown.contains(&golden_doubled),
        "one half is the golden's, rows doubled"
    );
}

fn cpuadd_on_the_console() -> crate::n64::console::N64Console {
    use crate::n64::console::N64Console;
    use crate::platform::app_context::AppContext;
    use crate::platform::emulator::Emulator;

    let path = roms().join("krom_cputest/CPUADD.N64");
    let image = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut console = N64Console::new(AppContext::new());
    console.load_rom(&image, "CPUADD.N64").unwrap();
    // The ROM prints its table and idles well within a second of console time.
    while console.fields() < 60 {
        next_field(&mut console);
    }
    console
}

fn next_field(console: &mut crate::n64::console::N64Console) {
    use crate::platform::emulator::Emulator;
    let fields = console.fields();
    while console.fields() == fields {
        console.run_cycles(u64::MAX);
        console.clear_ready_to_render();
    }
}

/// Row `y` of a 640-wide RGBA picture, as RGB.
fn rgb_row(rgba: &[u8], y: usize) -> Vec<u8> {
    rgba[y * 640 * 4..(y + 1) * 640 * 4]
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

/// A normal-resolution picture is shown as it was before nr-w1pc: the VI's 640-column raster
/// carries a 320-pixel line, and the screen is 320x240 of its even columns, the framebuffer's own
/// pixels, with none of the odd columns the VI's resample blends.
#[test]
fn a_320_wide_picture_keeps_the_normal_screen_on_the_console() {
    use crate::n64::console::N64Console;
    use crate::platform::app_context::AppContext;
    use crate::platform::emulator::Emulator;

    let path = roms().join("krom_rdp/CopyTextureRectangle16BPPRGBA16B320X240.N64");
    let image = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut console = N64Console::new(AppContext::new());
    console
        .load_rom(&image, "CopyTextureRectangle.N64")
        .unwrap();
    while console.fields() < 60 {
        console.run_cycles(u64::MAX);
        console.clear_ready_to_render();
    }
    assert_eq!(
        (console.screen_width(), console.screen_height()),
        (320, 240)
    );
    let frame = console
        .vi_frame_for_test()
        .expect("the ROM shows a picture");
    assert_eq!((frame.width, frame.height), (640, 240));
    let shown = console.screen_snapshot();
    let mut differing = 0;
    for y in 0..240 {
        for x in 0..320 {
            let want = &frame.rgba[(y * 640 + 2 * x) * 4..][..3];
            if &shown[(y * 320 + x) * 3..][..3] != want {
                differing += 1;
            }
        }
    }
    assert_eq!(
        differing, 0,
        "screen pixels differing from the raster's even columns"
    );
}
