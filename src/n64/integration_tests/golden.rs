//! Golden frames: what the video interface shows of Krom's test ROMs (nr-qwhh.9).
//!
//! Each ROM is run to its idle loop and the picture the VI presents is compared, pixel for pixel,
//! with a PNG in `roms/n64/automated_tests/golden/`. The pictures are NESER's own captures: the
//! CPUTest ROMs' PASS rows (checked by the Krom suites beside this one) vouch for their content;
//! the `krom_video` ROMs have none, so for them the picture is the only evidence. The ares
//! capture recipe is in `scripts/reference_capture/README.md`; its frames differ in size and
//! filtering from these, so the goldens are still not approved against ares (nr-qwhh.16; geometry decision: nr-k2zh). The
//! FrameBuffer ROMs' 32 bpp picture is four copies of one image because the ROM's own `Image.bin`
//! is tiled so. Set
//! `NESER_UPDATE_GOLDENS=1` to write them anew after a deliberate change, and look at the result.

use crate::n64::vi::Frame;
use std::path::PathBuf;

const INSTRUCTION_BUDGET: u64 = 100_000_000;
const IDLE_STEPS: u32 = 1000;
/// Vertical retraces run after the idle loop, so a DMA started just before it has landed.
const SETTLE_FRAMES: u64 = 4;

fn roms() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("roms/n64/automated_tests")
}

fn capture(rom: &str) -> Frame {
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
    let target = n64.bus.vi.frames() + SETTLE_FRAMES;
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
    Frame {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
    }
}

fn check(rom: &str, golden: &str) {
    let frame = capture(rom);
    let path = roms().join("golden").join(golden);
    if std::env::var_os("NESER_UPDATE_GOLDENS").is_some() {
        write_png(&path, &frame);
        return;
    }
    let want = read_png(&path);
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
    check("krom_cputest/CPUADD.N64", "CPUADD.png");
}

#[test]
fn a_cp0_exception_rom_matches_its_golden_frame() {
    check(
        "krom_cputest_cp0/ExceptionSyscall.n64",
        "ExceptionSyscall.png",
    );
}

#[test]
fn a_cp1_rom_matches_its_golden_frame() {
    check("krom_cputest_cp1/CP1ADD.N64", "CP1ADD.png");
}

// Krom's SetScreen and FrameBuffer ROMs, the suites the research skill names for the VI
// (`roms/n64/automated_tests/krom_video/README.md`).

#[test]
fn set_screen_ntsc_matches_its_golden_frame() {
    check("krom_video/SetScreenNTSC.N64", "SetScreenNTSC.png");
}

#[test]
fn set_screen_pal_matches_its_golden_frame() {
    check("krom_video/SetScreenPAL.N64", "SetScreenPAL.png");
}

#[test]
fn frame_buffer_cpu_16bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferCPU16BPP320X240.N64",
        "FrameBufferCPU16BPP320X240.png",
    );
}

#[test]
fn frame_buffer_dma_16bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferDMA16BPP320X240.N64",
        "FrameBufferDMA16BPP320X240.png",
    );
}

#[test]
fn frame_buffer_cpu_32bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferCPU32BPP640X480.N64",
        "FrameBufferCPU32BPP640X480.png",
    );
}

#[test]
fn frame_buffer_dma_32bpp_matches_its_golden_frame() {
    check(
        "krom_video/FrameBufferDMA32BPP640X480.N64",
        "FrameBufferDMA32BPP640X480.png",
    );
}

/// The CPU- and DMA-drawn frame buffers hold the same picture, so the two must show the same frame.
fn assert_same_picture(a: &str, b: &str) {
    let (a, b) = (capture(a), capture(b));
    assert_eq!((a.width, a.height), (b.width, b.height), "picture size");
    assert!(a.rgba == b.rgba, "CPU and DMA pictures differ");
}

#[test]
fn the_cpu_and_dma_16bpp_pictures_are_the_same() {
    assert_same_picture(
        "krom_video/FrameBufferCPU16BPP320X240.N64",
        "krom_video/FrameBufferDMA16BPP320X240.N64",
    );
}

#[test]
fn the_cpu_and_dma_32bpp_pictures_are_the_same() {
    assert_same_picture(
        "krom_video/FrameBufferCPU32BPP640X480.N64",
        "krom_video/FrameBufferDMA32BPP640X480.N64",
    );
}
