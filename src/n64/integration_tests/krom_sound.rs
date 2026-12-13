//! Krom's Sound/PCM ROMs for the audio interface (nr-qwhh.10), run headless.
//!
//! The ROMs (`roms/n64/automated_tests/krom_sound`, Unlicense, from
//! <https://github.com/PeterLemon/N64> `Sound/PCM`) queue a 16-bit stereo buffer of 492 576 bytes
//! (more than AI_LENGTH holds) at 44.1 kHz; DoubleShot waits for AI_STATUS to stop saying busy and then plays
//! it again at 22.05 kHz. No public suite checks the AI itself (n64-hardware-research): what is
//! proven is the number of frames the DAC takes, the rate it was set to and that the content is the
//! buffer in RDRAM, not a comparison with a reference emulator.

use std::path::PathBuf;

/// The ROMs write 492 576 to AI_LENGTH, which keeps 18 bits (n64brew: LENGTH[17:0], eight-byte
/// units): 230 432 bytes, 57 608 frames, are played.
const FRAMES: usize = (492_576 & 0x3FFF8) / 4;
const CPU_CLOCK: f64 = 93_750_000.0;

struct Played {
    /// Frames and the DAC rate in Hz current when each was taken.
    frames: Vec<((i16, i16), f64)>,
    /// The buffer the ROM programmed, as stereo frames.
    buffer: Vec<(i16, i16)>,
    cycles: f64,
}

fn play(name: &str, frames_wanted: usize) -> Played {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("roms/n64/automated_tests/krom_sound")
        .join(name);
    let rom = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut n64 = crate::n64::test_system::boot_rom(&rom);
    let mut frames = Vec::new();
    let mut buffer = Vec::new();
    let mut sample_at = 0;
    // Runs until the frames expected are in, or the DAC has been silent for a while (a ROM that
    // plays less than expected must fail the count, not hang).
    let mut last_frame_at = 0;
    while frames.len() < frames_wanted
        && n64.cpu.cycles() < 2_000_000_000
        && n64.cpu.cycles() < last_frame_at + 20_000_000
    {
        n64.step();
        if buffer.is_empty() && n64.bus.ai.read(0x0C) >> 30 & 1 == 1 {
            let at = n64.bus.ai.current_address() as usize;
            sample_at = at;
            buffer = (0..FRAMES)
                .map(|i| {
                    let b = n64.bus.rdram.be(at + i * 4..at + i * 4 + 4);
                    (
                        i16::from_be_bytes([b[0], b[1]]),
                        i16::from_be_bytes([b[2], b[3]]),
                    )
                })
                .collect();
        }
        let rate = n64.audio_sample_rate();
        let taken = n64.take_audio();
        if !taken.is_empty() {
            last_frame_at = n64.cpu.cycles();
        }
        frames.extend(taken.into_iter().map(|f| (f, rate)));
    }
    // The boot copies the ROM to RDRAM from 0x1000 on at the same offsets, so the buffer is the
    // ROM's bytes at the address the ROM programmed, and is not all silence.
    assert!(buffer.iter().any(|&f| f != (0, 0)), "the buffer is silent");
    let rom_frames: Vec<_> = rom[sample_at..sample_at + FRAMES * 4]
        .chunks(4)
        .map(|b| {
            (
                i16::from_be_bytes([b[0], b[1]]),
                i16::from_be_bytes([b[2], b[3]]),
            )
        })
        .collect();
    assert_eq!(buffer, rom_frames, "RDRAM holds the ROM's sample");
    Played {
        frames,
        buffer,
        cycles: n64.cpu.cycles() as f64,
    }
}

#[test]
fn single_shot_plays_its_buffer_once_at_44100_hz() {
    let p = play("SingleShotSTEREO16BIT.N64", FRAMES + 1000);
    assert_eq!(p.frames.len(), FRAMES, "the ROM queues one buffer");
    assert!(
        p.frames
            .iter()
            .all(|(_, r)| (r / 44100.0 - 1.0).abs() < 0.002)
    );
    let got: Vec<_> = p.frames.iter().map(|(f, _)| *f).collect();
    assert_eq!(got, p.buffer);
    // The frames at 44 136 Hz (DACRATE 1102) take this long on the console's clock; the run also
    // spends a little time booting.
    let seconds = FRAMES as f64 / 44_136.0;
    let elapsed = p.cycles / CPU_CLOCK;
    assert!(elapsed >= seconds && elapsed < seconds + 0.5, "{elapsed} s");
}

#[test]
fn double_shot_plays_the_buffer_again_at_22050_hz() {
    let p = play("DoubleShotSTEREO16BIT.N64", 2 * FRAMES + 1000);
    assert_eq!(p.frames.len(), 2 * FRAMES);
    let (first, second) = p.frames.split_at(FRAMES);
    assert!(first.iter().all(|(_, r)| (r / 44100.0 - 1.0).abs() < 0.002));
    assert!(
        second
            .iter()
            .all(|(_, r)| (r / 22050.0 - 1.0).abs() < 0.002)
    );
    for half in [first, second] {
        let got: Vec<_> = half.iter().map(|(f, _)| *f).collect();
        assert_eq!(got, p.buffer);
    }
}
