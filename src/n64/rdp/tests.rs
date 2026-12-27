use super::*;
use crate::n64::rdram::with_be;

const LIST: u32 = 0x1000;
const FB: u32 = 0x4000;

fn rect_word(op: u64, xl: u64, yl: u64, tile: u64, xh: u64, yh: u64) -> u64 {
    op << 56 | xl << 44 | yl << 32 | tile << 24 | xh << 12 | yh
}

fn set_image(op: u64, size: u64, width: u64, addr: u64) -> u64 {
    op << 56 | size << 51 | (width - 1) << 32 | addr
}

fn scissor(xh: u64, yh: u64, xl: u64, yl: u64) -> u64 {
    0x2D << 56 | xh << 44 | yh << 32 | xl << 12 | yl
}

fn modes(cycle: u64, extra: u64) -> u64 {
    0x2F << 56 | cycle << 52 | extra
}

fn load(op: u64, tile: u64, sl: u64, tl: u64, sh: u64, th: u64) -> u64 {
    op << 56 | sl << 44 | tl << 32 | tile << 24 | sh << 12 | th
}

#[allow(clippy::too_many_arguments)]
fn set_tile(format: u64, size: u64, line: u64, tmem: u64, tile: u64, palette: u64) -> u64 {
    0x35 << 56 | format << 53 | size << 51 | line << 41 | tmem << 32 | tile << 24 | palette << 20
}

/// RDRAM holding `commands` at LIST, with the program having written DPC_START and DPC_END.
fn run(rdp: &mut Rdp, rdram: &mut [u8], commands: &[u64]) -> bool {
    for (i, c) in commands.iter().enumerate() {
        let at = LIST as usize + i * 8;
        rdram[at..at + 8].copy_from_slice(&c.to_be_bytes());
    }
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, LIST, m, &[]));
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_0004, LIST + commands.len() as u32 * 8, m, &[])
    })
}

fn pixel16(rdram: &[u8], x: usize, y: usize, width: usize) -> u16 {
    let at = FB as usize + (y * width + x) * 2;
    u16::from_be_bytes([rdram[at], rdram[at + 1]])
}

fn setup() -> (Rdp, Vec<u8>) {
    (Rdp::new(), vec![0; 0x10000])
}

#[test]
fn dpc_registers_read_back_what_was_written_and_current_follows_the_commands() {
    let (mut rdp, mut rdram) = setup();
    run(&mut rdp, &mut rdram, &[0x27 << 56, 0x27 << 56]);
    assert_eq!(rdp.read(0x0410_0000), LIST);
    assert_eq!(rdp.read(0x0410_0004), LIST + 16);
    assert_eq!(rdp.read(0x0410_0008), LIST + 16);
    // The window mirrors every 0x20 bytes.
    assert_eq!(rdp.read(0x0410_0028), LIST + 16);
    assert_eq!(rdp.read(0x0410_000C) & STATUS_START_PENDING, 0);
}

#[test]
fn writing_start_alone_leaves_a_transfer_pending() {
    let (mut rdp, mut rdram) = setup();
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, LIST, m, &[]));
    assert_ne!(rdp.read(0x0410_000C) & STATUS_START_PENDING, 0);
}

#[test]
fn a_second_start_write_is_ignored_until_end_is_written() {
    // nemu64-test "RSP STATUS: start-valid", on the console.
    let (mut rdp, mut rdram) = setup();
    with_be(&mut rdram[..], |m| rdp.write(0x0410_000C, 8, m, &[]));
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, 0x1238, m, &[]));
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_0000, 0x12_3450, m, &[])
    });
    assert_eq!(rdp.read(0x0410_0000), 0x1238);
    assert_eq!(rdp.read(0x0410_0008), 0);
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0004, 0x1238, m, &[]));
    assert_eq!(rdp.read(0x0410_0008), 0x1238);
    assert_eq!(rdp.read(0x0410_000C) & STATUS_START_PENDING, 0);
}

#[test]
fn status_flags_follow_a_run_the_way_the_console_shows_them() {
    // nemu64-test "RDP STATUS: Flags during a run": the status is exactly command buffer ready +
    // pipe busy + gclk from the first END write until a Sync Full has run, command buffer ready after.
    let (mut rdp, mut rdram) = setup();
    for (i, c) in [0x27u64 << 56, 0x29 << 56, 0x29 << 56].iter().enumerate() {
        rdram[LIST as usize + i * 8..][..8].copy_from_slice(&c.to_be_bytes());
    }
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, LIST, m, &[]));
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0004, LIST, m, &[]));
    assert_eq!(rdp.read(0x0410_000C), 0xA8);
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0004, LIST + 8, m, &[]));
    assert_eq!(rdp.read(0x0410_000C), 0xA8);
    assert!(with_be(&mut rdram[..], |m| rdp.write(
        0x0410_0004,
        LIST + 16,
        m,
        &[]
    )));
    assert_eq!(rdp.read(0x0410_000C), 0x80);
    assert!(with_be(&mut rdram[..], |m| rdp.write(
        0x0410_0004,
        LIST + 24,
        m,
        &[]
    )));
    assert_eq!(rdp.read(0x0410_000C), 0x80);
    assert_eq!(rdp.read(0x0410_0000), LIST);
}

#[test]
fn status_bits_set_and_clear_in_pairs() {
    let (mut rdp, mut rdram) = setup();
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_000C, 0b10_10_10, m, &[])
    });
    assert_eq!(rdp.read(0x0410_000C) & 7, 7);
    // Both a set and a clear for one bit change nothing.
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_000C, 0b11_00_00, m, &[])
    });
    assert_eq!(rdp.read(0x0410_000C) & 7, 7);
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_000C, 0b01_01_01, m, &[])
    });
    assert_eq!(rdp.read(0x0410_000C) & 7, 0);
}

#[test]
fn every_command_form_is_skipped_by_its_length() {
    let (mut rdp, mut rdram) = setup();
    for (op, words) in [
        (0x08, 4),
        (0x09, 6),
        (0x0A, 12),
        (0x0B, 14),
        (0x0C, 12),
        (0x0F, 22),
    ] {
        let mut list = vec![0u64; words + 1];
        list[0] = op << 56;
        list[words] = 0x29 << 56;
        assert!(run(&mut rdp, &mut rdram, &list), "triangle {op:#x}");
        assert_eq!(rdp.read(8), LIST + (words as u32 + 1) * 8);
    }
    assert!(run(&mut rdp, &mut rdram, &[0x24 << 56, 0, 0x29 << 56]));
    assert_eq!(rdp.read(8), LIST + 24);
}

#[test]
fn sync_full_reports_the_interrupt_and_clears_pipe_busy() {
    let (mut rdp, mut rdram) = setup();
    assert!(!run(&mut rdp, &mut rdram, &[0x27 << 56]));
    assert_ne!(rdp.read(0x0410_000C) & STATUS_PIPE_BUSY, 0);
    assert!(run(&mut rdp, &mut rdram, &[0x29 << 56]));
    assert_eq!(rdp.read(0x0410_000C) & STATUS_PIPE_BUSY, 0);
}

#[test]
fn a_command_cut_off_by_dpc_end_waits_for_the_rest() {
    let (mut rdp, mut rdram) = setup();
    let list = [0x24u64 << 56, 0];
    for (i, c) in list.iter().enumerate() {
        rdram[LIST as usize + i * 8..][..8].copy_from_slice(&c.to_be_bytes());
    }
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, LIST, m, &[]));
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0004, LIST + 8, m, &[]));
    assert_eq!(rdp.read(8), LIST);
    with_be(&mut rdram[..], |m| {
        rdp.write(0x0410_0004, LIST + 16, m, &[])
    });
    assert_eq!(rdp.read(8), LIST + 16);
}

#[test]
fn commands_come_from_dmem_with_xbus() {
    let (mut rdp, mut rdram) = setup();
    let mut dmem = vec![0u8; 0x1000];
    dmem[..8].copy_from_slice(&(0x29u64 << 56).to_be_bytes());
    with_be(&mut rdram[..], |m| rdp.write(0x0410_000C, 2, m, &dmem));
    with_be(&mut rdram[..], |m| rdp.write(0x0410_0000, 0, m, &dmem));
    assert!(with_be(&mut rdram[..], |m| rdp.write(
        0x0410_0004,
        8,
        m,
        &dmem
    )));
}

#[test]
fn freeze_holds_the_commands_until_it_is_cleared() {
    let (mut rdp, mut rdram) = setup();
    with_be(&mut rdram[..], |m| rdp.write(0x0410_000C, 8, m, &[]));
    assert!(!run(&mut rdp, &mut rdram, &[0x29 << 56]));
    assert!(with_be(&mut rdram[..], |m| rdp.write(
        0x0410_000C,
        4,
        m,
        &[]
    )));
}

#[test]
fn fill_16_bit_alternates_the_two_halves_of_the_fill_colour() {
    let (mut rdp, mut rdram) = setup();
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 8 << 2, 4 << 2),
            modes(3, 0),
            set_image(0x3F, 2, 8, FB as u64),
            0x37 << 56 | 0x1234_5678,
            rect_word(0x36, 3 << 2, 1 << 2, 0, 1 << 2, 1 << 2),
        ],
    );
    // x = 1..=3, y = 1..=1: inclusive on the right.
    let row: Vec<u16> = (0..5).map(|x| pixel16(&rdram, x, 1, 8)).collect();
    assert_eq!(row, [0, 0x5678, 0x1234, 0x5678, 0]);
    assert_eq!(pixel16(&rdram, 1, 2, 8), 0);
    assert_eq!(pixel16(&rdram, 1, 0, 8), 0);
}

#[test]
fn fill_32_bit_writes_the_whole_colour() {
    let (mut rdp, mut rdram) = setup();
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 8 << 2, 4 << 2),
            modes(3, 0),
            set_image(0x3F, 3, 8, FB as u64),
            0x37 << 56 | 0xAABB_CCDD,
            rect_word(0x36, 1 << 2, 0, 0, 0, 0),
        ],
    );
    assert_eq!(
        rdram[FB as usize..FB as usize + 12],
        [0xAA, 0xBB, 0xCC, 0xDD, 0xAA, 0xBB, 0xCC, 0xDD, 0, 0, 0, 0]
    );
}

#[test]
fn fill_stops_at_the_scissor_and_ignores_other_cycle_types() {
    let (mut rdp, mut rdram) = setup();
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(2 << 2, 1 << 2, 4 << 2, 3 << 2),
            modes(3, 0),
            set_image(0x3F, 3, 8, FB as u64),
            0x37 << 56 | 1,
            rect_word(0x36, 7 << 2, 7 << 2, 0, 0, 0),
        ],
    );
    let px = |x: usize, y: usize| rdram[FB as usize + (y * 8 + x) * 4 + 3];
    assert_eq!((px(1, 1), px(2, 1), px(4, 1), px(5, 1)), (0, 1, 1, 0));
    assert_eq!((px(2, 0), px(2, 2), px(2, 3)), (0, 1, 0));
    // COPY mode has no Fill Rectangle: nothing is drawn.
    let (mut rdp, mut rdram) = setup();
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 32, 32),
            modes(2, 0),
            set_image(0x3F, 3, 8, FB as u64),
            0x37 << 56 | 1,
            rect_word(0x36, 28, 28, 0, 0, 0),
        ],
    );
    assert!(rdram[FB as usize..FB as usize + 64].iter().all(|&b| b == 0));
}

fn put16(rdram: &mut [u8], at: usize, texels: &[u16]) {
    for (i, t) in texels.iter().enumerate() {
        rdram[at + i * 2..at + i * 2 + 2].copy_from_slice(&t.to_be_bytes());
    }
}

const TEX: usize = 0x6000;

#[test]
fn load_tile_and_copy_a_texture_rectangle_with_alpha_compare() {
    let (mut rdp, mut rdram) = setup();
    // 4x2 texels, the second texel's alpha bit clear.
    put16(
        &mut rdram,
        TEX,
        &[
            0x0001, 0xFFFE, 0xF001, 0x0003, 0x1111, 0x2221, 0x3331, 0x4441,
        ],
    );
    let tex_rect = [
        // lrx 3, lry 1, ulx 0, uly 0, tile 0
        rect_word(0x24, 3 << 2, 1 << 2, 0, 0, 0),
        (4 << 10) << 16 | (1 << 10),
    ];
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 8 << 2, 4 << 2),
            modes(3, 0),
            set_image(0x3F, 2, 8, FB as u64),
            0x37 << 56 | 0x00AA_00AA,
            rect_word(0x36, 7 << 2, 3 << 2, 0, 0, 0),
            modes(2, 1),
            set_image(0x3D, 2, 4, TEX as u64),
            set_tile(0, 2, 1, 0, 0, 0),
            load(0x34, 0, 0, 0, 3 << 2, 1 << 2),
            tex_rect[0],
            tex_rect[1],
            0x29 << 56,
        ],
    );
    let row0: Vec<u16> = (0..5).map(|x| pixel16(&rdram, x, 0, 8)).collect();
    // Texel 1 has alpha 0 and leaves the fill colour; texel 3 (0x0003) has it set.
    assert_eq!(row0, [0x0001, 0x00AA, 0xF001, 0x0003, 0x00AA]);
    let row1: Vec<u16> = (0..4).map(|x| pixel16(&rdram, x, 1, 8)).collect();
    assert_eq!(row1, [0x1111, 0x2221, 0x3331, 0x4441]);
}

#[test]
fn a_load_tile_with_its_corners_the_wrong_way_round_loads_nothing() {
    let (mut rdp, mut rdram) = setup();
    run(
        &mut rdp,
        &mut rdram,
        &[
            set_image(0x3D, 2, 4, TEX as u64),
            set_tile(0, 2, 1, 0, 0, 0),
            load(0x34, 0, 3 << 2, 0, 1 << 2, 0),
        ],
    );
    assert!(rdp.tmem.bytes.iter().all(|&b| b == 0));
}

#[test]
fn copy_through_a_256_colour_palette_and_clamped_coordinates() {
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0x1001, 0x2001, 0x3001, 0x4001]);
    rdram[0x7000..0x7008].copy_from_slice(&[3, 2, 1, 0, 0, 0, 0, 0]);
    let mut clamp_tile = set_tile(2, 1, 1, 0, 0, 0);
    // Clamp S and T, no mask.
    clamp_tile |= 1 << 9 | 1 << 19;
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 8 << 2, 4 << 2),
            set_image(0x3F, 2, 8, FB as u64),
            modes(2, 1 << 47),
            set_image(0x3D, 2, 4, TEX as u64),
            set_tile(0, 0, 0, 0x100, 0, 0),
            load(0x30, 0, 0, 0, 3 << 2, 0),
            set_image(0x3D, 1, 8, 0x7000),
            set_tile(2, 1, 1, 0, 0, 0),
            load(0x34, 0, 0, 0, 3 << 2, 0),
            clamp_tile,
            load(0x32, 0, 0, 0, 3 << 2, 0),
            // 8 pixels wide: texels 4 to 7 lie past the tile and clamp to its last column.
            rect_word(0x24, 7 << 2, 0, 0, 0, 0),
            (4 << 10) << 16,
        ],
    );
    let row: Vec<u16> = (0..8).map(|x| pixel16(&rdram, x, 0, 8)).collect();
    assert_eq!(
        row,
        [
            0x4001, 0x3001, 0x2001, 0x1001, 0x1001, 0x1001, 0x1001, 0x1001
        ]
    );
}

#[test]
fn load_tile_swaps_the_halves_of_odd_rows() {
    let (mut rdp, mut rdram) = setup();
    put16(
        &mut rdram,
        TEX,
        &[
            0x0101, 0x0202, 0x0303, 0x0404, 0x0505, 0x0606, 0x0707, 0x0808,
        ],
    );
    run(
        &mut rdp,
        &mut rdram,
        &[
            set_image(0x3D, 2, 4, TEX as u64),
            set_tile(0, 2, 1, 0, 0, 0),
            load(0x34, 0, 0, 0, 3 << 2, 1 << 2),
        ],
    );
    assert_eq!(rdp.tmem.bytes[0..4], [1, 1, 2, 2]);
    assert_eq!(rdp.tmem.bytes[8..16], [7, 7, 8, 8, 5, 5, 6, 6]);
}

#[test]
fn load_block_swaps_odd_lines_by_the_dxt_counter() {
    let (mut rdp, mut rdram) = setup();
    rdram[TEX..TEX + 32].copy_from_slice(&(0..32).collect::<Vec<u8>>());
    // 16 texels of 16 bits = 4 words, two words a line: dxt = 1.0 / 2 words = 0x400.
    run(
        &mut rdp,
        &mut rdram,
        &[
            set_image(0x3D, 2, 16, TEX as u64),
            set_tile(0, 2, 2, 0, 0, 0),
            0x33 << 56 | 15 << 12 | 0x400,
        ],
    );
    assert_eq!(rdp.tmem.bytes[0..16], (0..16).collect::<Vec<u8>>()[..]);
    assert_eq!(rdp.tmem.bytes[16..24], [20, 21, 22, 23, 16, 17, 18, 19]);
}

#[test]
fn copy_through_a_palette_looks_the_index_up_in_upper_tmem() {
    let (mut rdp, mut rdram) = setup();
    // 16 entries at the start of upper TMEM: entry n is 0x1001 + 2n.
    let palette: Vec<u16> = (0..16).map(|n| 0x1001 + n * 2).collect();
    put16(&mut rdram, TEX, &palette);
    // One row of 8 CI4 texels, indexes 0 to 7, loaded as 16-bit texels the way Krom does.
    rdram[0x7000..0x7008].copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0, 0, 0, 0]);
    run(
        &mut rdp,
        &mut rdram,
        &[
            scissor(0, 0, 8 << 2, 4 << 2),
            set_image(0x3F, 2, 8, FB as u64),
            modes(2, 1 << 47),
            set_image(0x3D, 2, 16, TEX as u64),
            set_tile(0, 0, 0, 0x100, 0, 0),
            load(0x30, 0, 0, 0, 15 << 2, 0),
            set_image(0x3D, 2, 4, 0x7000),
            set_tile(0, 2, 1, 0, 0, 0),
            load(0x34, 0, 0, 0, 3 << 2, 0),
            set_tile(2, 0, 1, 0, 0, 0),
            rect_word(0x24, 7 << 2, 0, 0, 0, 0),
            (4 << 10) << 16,
        ],
    );
    let row: Vec<u16> = (0..8).map(|x| pixel16(&rdram, x, 0, 8)).collect();
    assert_eq!(
        row,
        [
            0x1001, 0x1003, 0x1005, 0x1007, 0x1009, 0x100B, 0x100D, 0x100F
        ]
    );
}

// ---- triangles, the combiner, the blender and the Z buffer (nr-qwhh.8) ----

/// A Fill Triangle's four base words: right-major flag `flip`, the edges in whole pixels.
#[allow(clippy::too_many_arguments)]
fn triangle(
    op: u64,
    flip: u64,
    yl: u64,
    ym: u64,
    yh: u64,
    xl: i64,
    dxl: i64,
    xh: i64,
    dxh: i64,
    xm: i64,
    dxm: i64,
) -> Vec<u64> {
    let edge =
        |x: i64, dx: i64| ((x << 16) as u64 & 0x0FFF_FFFF) << 32 | (dx << 16) as u64 & 0x3FFF_FFFF;
    vec![
        op << 56 | flip << 55 | yl << 32 | ym << 16 | yh,
        edge(xl, dxl),
        edge(xh, dxh),
        edge(xm, dxm),
    ]
}

fn pixel32(rdram: &[u8], x: usize, y: usize) -> [u8; 4] {
    let at = FB as usize + (y * 16 + x) * 4;
    rdram[at..at + 4].try_into().unwrap()
}

/// Other Modes bits for no RGB dither, for the tests that assert exact channel values (the dither
/// select 0 that `modes` = 0 names is the magic square).
const NO_RGB_DITHER: u64 = 3 << 38;

fn colors(prim: u32, combine: u64, modes: u64) -> Vec<u64> {
    vec![
        scissor(0, 0, 16 << 2, 16 << 2),
        set_image(0x3F, 3, 16, FB as u64),
        0x2F << 56 | modes,
        0x3C << 56 | combine,
        0x3A << 56 | prim as u64,
    ]
}

/// Set Combine Mode for cycle 1 only: `(A - B) * C + D` of RGB and alpha, given as field values.
fn combine1(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // RGB A_1 40:37, C_1 36:32, B_1 27:24, D_1 8:6; alpha is zero (A=B=C=D=COMBINED -> 0 - 0).
    a << 37 | c << 32 | b << 24 | d << 6
}

#[test]
fn a_flat_triangle_covers_the_pixels_between_its_edges_and_not_those_outside() {
    // Left edge x = 2 (vertical), right edge from (6, 2) to (2, 6): pixel rows 2..5, a pixel
    // covered when its left edge is on or inside both edges.
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3) /* PRIM */, 0);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    // Row 2 spans x 2..5, row 5 only x 2.
    assert_eq!(pixel32(&rdram, 2, 2)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 5, 2)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 6, 2), [0; 4]);
    assert_eq!(pixel32(&rdram, 1, 2), [0; 4]);
    assert_eq!(pixel32(&rdram, 2, 5)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 3, 5), [0; 4]);
    assert_eq!(pixel32(&rdram, 2, 6), [0; 4]);
}

#[test]
fn the_combiner_saturates_between_256_and_383_and_wraps_above() {
    // (A - B) * C + D with A = 1 (0x100), B = 0, C = PRIM alpha 255, D = PRIM: 0x100 * 255 >> 8
    // + 100 = 355 saturates to 255; with D = 200 the sum is 455 and wraps to 0.
    for (prim, want) in [(0x6464_64FFu32, 255u8), (0xC8C8_C8FF, 0)] {
        let (mut rdp, mut rdram) = setup();
        let mut list = colors(prim, combine1(6, 15, 10, 3), 0);
        list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        run(&mut rdp, &mut rdram, &list);
        assert_eq!(pixel32(&rdram, 2, 2)[0], want, "prim {prim:#x}");
    }
}

#[test]
fn a_nearer_triangle_wins_the_z_buffer_whatever_order_they_are_drawn_in() {
    let (mut rdp, mut rdram) = setup();
    // Z buffer at 0x6000 cleared to 0xFFFF.
    for b in &mut rdram[0x6000..0x6000 + 16 * 16 * 2] {
        *b = 0xFF;
    }
    let modes = 1 << 4 | 1 << 5; // z compare and update
    let zwords = |z: u64| [z << 48, 0];
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), modes);
    list.push(0x3E << 56 | 0x6000);
    for (prim, z) in [
        (0xFF00_00FFu64, 100u64),
        (0x00FF_00FF, 50),
        (0x0000_FFFF, 200),
    ] {
        list.push(0x3A << 56 | prim);
        list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        list.extend(zwords(z));
    }
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(
        pixel32(&rdram, 2, 2)[..3],
        [0, 255, 0],
        "the nearest, z 50, stays"
    );
}

/// The combiner runs `list` costs.
fn combiner_runs(rdp: &mut Rdp, rdram: &mut [u8], list: &[u64]) -> u32 {
    let before = super::pipeline::COMBINER_RUNS.get();
    run(rdp, rdram, list);
    super::pipeline::COMBINER_RUNS.get() - before
}

#[test]
fn a_pixel_behind_the_z_buffer_costs_no_combiner_run() {
    let (mut rdp, mut rdram) = setup();
    for b in &mut rdram[0x6000..0x6000 + 16 * 16 * 2] {
        *b = 0xFF;
    }
    let mut list = colors(RED, combine1(15, 15, 0, 3), 1 << 4 | 1 << 5);
    list.push(0x3E << 56 | 0x6000);
    let mut at_depth = |z: u64| {
        list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        list.extend([z << 48, 0]);
        let runs = combiner_runs(&mut rdp, &mut rdram, &list);
        list.clear();
        runs
    };
    // Depths the Z buffer's format stores exactly.
    let nearer = at_depth(64);
    assert!(nearer > 0);
    assert_eq!(at_depth(128), 0, "every pixel is behind the one drawn");
    assert_eq!(at_depth(32), nearer, "nearer still draws");
}

#[test]
fn a_pixel_without_coverage_costs_no_combiner_run() {
    // A slanted triangle, whose partly covered pixels AA_EN off and on treat differently, and one
    // whose span ends on a pixel no sample covers.
    for tri in [
        triangle(0x08, 0, 24, 24, 8, 2, 0, 6, 1, 2, 0),
        triangle(0x08, 1, 16, 16, 12, 6, 0, 2, 0, 6, 0),
    ] {
        for aa in [0, 1 << 3] {
            let (mut rdp, mut rdram) = setup();
            let mut list = colors(RED, combine1(15, 15, 0, 3), aa);
            list.extend_from_slice(&tri);
            let runs = combiner_runs(&mut rdp, &mut rdram, &list);
            let written = (0..16 * 16)
                .filter(|i| pixel32(&rdram, i % 16, i / 16) != [0; 4])
                .count();
            assert_eq!(runs as usize, written, "AA_EN {aa}, {:#x}", tri[0]);
        }
    }
}

#[test]
fn a_pixel_the_depth_test_rejects_still_hands_its_memory_colour_on() {
    // As for alpha compare: the Z buffer holds depth 0 under columns 2 and 4, so those pixels at
    // depth 1 are hidden and x 3 and 5 show the memory colour read for them.
    let modes = FIRST_CYCLE_IS_MEMORY | 1 << 6 | 1 << 4 | 1 << 2;
    let (mut rdp, mut rdram) = setup();
    for (i, px) in rdram[FB as usize..FB as usize + 16 * 16 * 4]
        .chunks_mut(4)
        .enumerate()
    {
        px.copy_from_slice(&[(i % 8) as u8 * 32, 0, 0, 0xE0]);
    }
    for (i, z) in rdram[0x6000..0x6000 + 16 * 16 * 2]
        .chunks_mut(2)
        .enumerate()
    {
        let far = if i % 2 == 0 { 0 } else { 0xFF };
        z.fill(far);
    }
    let mut list = colors(0xFF, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | 1 << 16); // primitive depth 1
    list.extend(triangle(0x08, 1, 12, 12, 8, 6, 0, 2, 0, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(
        [2, 3, 4, 5].map(|x| pixel32(&rdram, x, 2)[0]),
        [64, 64, 128, 128]
    );
}

#[test]
fn force_blend_mixes_the_pixel_with_memory_by_alpha() {
    let (mut rdp, mut rdram) = setup();
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 200, 0xE0]);
    }
    // P = combiner, A = combiner alpha, M = memory, B = 1 - A: half alpha mixes half and half.
    let modes = 1 << 14 | 1 << 6 | 1 << 22; // force blend, image read, M = memory
    let mut list = colors(0xFC00_0080, combine1(15, 15, 0, 3) | 3, modes);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    let px = pixel32(&rdram, 2, 2);
    assert!((px[0] as i32 - 126).abs() <= 8, "{px:?}");
    assert!((px[2] as i32 - 100).abs() <= 8, "{px:?}");
}

#[test]
fn alpha_compare_adds_the_magic_dither_to_the_alpha_before_comparing() {
    // Krom's AlphaCompare on the console: a texel of alpha 0 against a threshold of 4 survives
    // in the pixels whose magic dither value is at least 4, which is a checkerboard, not all or
    // nothing (alpha dither select 0 = magic matrix, the same table as the RGB dither).
    let magic = [0, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_0000, combine1(15, 15, 0, 3) | 3, 1);
    list.push(0x39 << 56 | 4);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    for (x, y) in [
        (2, 2),
        (3, 2),
        (4, 2),
        (5, 2),
        (2, 3),
        (3, 3),
        (4, 3),
        (2, 4),
    ] {
        let drawn = pixel32(&rdram, x, y)[0] != 0;
        assert_eq!(drawn, magic[(y & 3) * 4 + (x & 3)] >= 4, "pixel ({x}, {y})");
    }
}

#[test]
fn alpha_dither_select_inverts_or_removes_the_pattern() {
    let magic = [0, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
    for (sel, want) in [(1u64, (|d: i32| !d & 7) as fn(i32) -> i32), (3, |_| 0)] {
        let (mut rdp, mut rdram) = setup();
        let mut list = colors(0xFF00_0000, combine1(15, 15, 0, 3) | 3, 1 | sel << 36);
        list.push(0x39 << 56 | 4);
        list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        run(&mut rdp, &mut rdram, &list);
        for (x, y) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
            let drawn = pixel32(&rdram, x, y)[0] != 0;
            assert_eq!(
                drawn,
                want(magic[(y & 3) * 4 + (x & 3)]) >= 4,
                "select {sel} ({x}, {y})"
            );
        }
    }
}

#[test]
fn a_fully_transparent_pixel_leaves_a_16_bit_frame_buffer_untouched_by_the_magic_square_dither() {
    // nr-qwhh.17: memory colour is read as the 5-bit value shifted up (the low three bits are 0),
    // so a blend that returns memory unchanged survives the dither. Read back with the bits
    // replicated, green 28 became 231 and the dither carried it to 29: a faint tint around every
    // transparent texel.
    let (mut rdp, mut rdram) = setup();
    let background = 31u16 << 11 | 28 << 6 | 1;
    put16(&mut rdram, FB as usize, &[background; 16 * 16]);
    let modes = 1 << 14 | 1 << 6 | 1 << 22; // force blend, image read, M = memory
    let mut list = colors(0, combine1(15, 15, 0, 3) | 3, modes);
    list[1] = set_image(0x3F, 2, 16, FB as u64);
    list.extend(triangle(0x08, 0, 56, 8, 8, 2, 0, 14, -1, 14, 0));
    run(&mut rdp, &mut rdram, &list);
    for y in 2..8 {
        for x in 2..12 {
            assert_eq!(pixel16(&rdram, x, y, 16), background, "({x}, {y})");
        }
    }
}

#[test]
fn a_fill_mode_triangle_fills_both_major_directions() {
    for (flip, xl, xm) in [(0u64, 2i64, 2i64), (1, 6, 6)] {
        let (mut rdp, mut rdram) = setup();
        let mut list = vec![
            scissor(0, 0, 16 << 2, 16 << 2),
            modes(3, 0),
            set_image(0x3F, 3, 16, FB as u64),
            0x37 << 56 | 0x1122_3344,
        ];
        // A flat-sided triangle: the right edge slants in, the left edge x = 2 (or the reverse).
        let (xh, dxh) = if flip == 0 { (6, -1) } else { (2, 1) };
        list.extend(triangle(0x08, flip, 24, 24, 8, xl, 0, xh, dxh, xm, 0));
        run(&mut rdp, &mut rdram, &list);
        let covered = |x: usize, y: usize| pixel32(&rdram, x, y) != [0; 4];
        // Fill mode draws every pixel either edge touches on any sub-scanline, both ends
        // inclusive (nr-h1l7: Krom's FillTriangle and angrylion-rdp-plus).
        if flip == 0 {
            assert!(covered(2, 2) && covered(6, 2) && !covered(7, 2) && !covered(1, 2));
            assert!(covered(2, 5) && covered(3, 5) && !covered(4, 5));
        } else {
            assert!(covered(2, 2) && covered(6, 2) && !covered(7, 2) && !covered(1, 2));
            assert!(covered(5, 5) && covered(6, 5) && !covered(4, 5));
        }
    }
}

#[test]
fn a_fill_mode_triangle_includes_the_scissors_right_column() {
    let (mut rdp, mut rdram) = setup();
    let mut list = vec![
        scissor(0, 0, 8 << 2, 16 << 2),
        modes(3, 0),
        set_image(0x3F, 3, 16, FB as u64),
        0x37 << 56 | 0x1122_3344,
    ];
    list.extend(triangle(0x08, 1, 24, 24, 8, 12, 0, 2, 0, 12, 0));
    run(&mut rdp, &mut rdram, &list);
    assert_ne!(pixel32(&rdram, 8, 2), [0; 4]);
    assert_eq!(pixel32(&rdram, 9, 2), [0; 4]);
}

#[test]
fn a_copy_triangle_starts_its_texture_at_the_scissor_and_draws_its_right_column() {
    // Major edge at x = 0, left of the scissor (2..6): the console starts s at the clipped
    // column, not at the edge (angrylion-rdp-plus `render_spans_copy`).
    let (mut rdp, mut rdram) = setup();
    let texels = [
        0x0801u16, 0x1001, 0x1801, 0x2001, 0x2801, 0x3001, 0x3801, 0x4001,
    ];
    put16(&mut rdram, TEX, &texels);
    let mut list = vec![
        scissor(2 << 2, 0, 6 << 2, 16 << 2),
        modes(2, 0),
        set_image(0x3F, 2, 16, FB as u64),
        set_image(0x3D, 2, 8, TEX as u64),
        set_tile(0, 2, 2, 0, 0, 0),
        load(0x34, 0, 0, 0, 7 << 2, 0),
    ];
    list.extend(triangle(0x0A, 1, 24, 24, 8, 12, 0, 0, 0, 12, 0));
    // s = 0, four texels per four pixels across; t constant.
    list.extend([0, 128 << 48, 0, 0, 0, 0, 0, 0]);
    run(&mut rdp, &mut rdram, &list);
    let row: Vec<u16> = (1..8).map(|x| pixel16(&rdram, x, 2, 16)).collect();
    assert_eq!(row, [0, 0x0801, 0x1001, 0x1801, 0x2001, 0x2801, 0]);
}

#[test]
fn attributes_are_offset_by_the_edge_when_the_major_edge_leans_with_flip() {
    // Left-major (flip) triangle whose major edge moves left going down: the console takes the
    // attributes at the fourth sub-scanline, adding 3/4 of (de - dy) (nr-h1l7: Krom's textured
    // triangles, angrylion-rdp-plus). r = 96, de = 16 per line, nothing across.
    for (dy, want) in [(0u64, [108u8, 124]), (16, [96, 112])] {
        let (mut rdp, mut rdram) = setup();
        let mut list = colors(0, combine1(15, 15, 0, 4), NO_RGB_DITHER);
        list.extend(triangle(0x0C, 1, 24, 8, 8, 10, 0, 6, -1, 10, 0));
        list.extend([96 << 48, 0, 0, 0, 16 << 48, dy << 48, 0, 0]);
        run(&mut rdp, &mut rdram, &list);
        assert_eq!(
            [pixel32(&rdram, 8, 2)[0], pixel32(&rdram, 8, 3)[0]],
            want,
            "dy {dy}"
        );
    }
}

#[test]
fn the_3_point_filter_rounds_the_sum_of_its_terms_once() {
    // A quarter of the way from black to white: (255 * 8 + 16) >> 5 = 64, not 63.
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0x0001, 0xFFFF, 0x0001, 0xFFFF]);
    let mut list = colors(0, combine1(6, 15, 1, 15), 1 << 45);
    list.extend([
        set_image(0x3D, 2, 4, TEX as u64),
        set_tile(0, 2, 1, 0, 0, 0),
        load(0x34, 0, 0, 0, 3 << 2, 0),
        rect_word(0x24, 1 << 2, 1 << 2, 0, 0, 0),
        8 << 48 | (1 << 10) << 16,
    ]);
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 0, 0)[..3], [64, 64, 64]);
}

#[test]
fn the_3_point_filter_mixes_from_the_upper_right_texel_past_the_diagonal() {
    // s 3/4 and t 1/2 into black-white columns: from white, 1/4 of the way back to black,
    // 255 + ((-255 * 8 + 16) >> 5) = 191.
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0x0001, 0xFFFF, 0x0001, 0xFFFF]);
    let mut list = colors(0, combine1(6, 15, 1, 15), 1 << 45 | NO_RGB_DITHER);
    list.extend([
        set_image(0x3D, 2, 4, TEX as u64),
        set_tile(0, 2, 1, 0, 0, 0),
        load(0x34, 0, 0, 0, 3 << 2, 0),
        rect_word(0x24, 1 << 2, 1 << 2, 0, 0, 0),
        24 << 48 | 16 << 32 | (1 << 10) << 16,
    ]);
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 0, 0)[..3], [191, 191, 191]);
}

#[test]
fn shade_interpolates_across_a_scanline() {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0, combine1(15, 15, 0, 4), 0);
    let mut words = triangle(0x0C, 0, 24, 8, 8, 2, 0, 6, 0, 6, 0);
    // r = 96 at the major edge x = 6, +16 per pixel across; alpha unused.
    words.extend([96 << 48, 16 << 48, 0, 0, 0, 0, 0, 0]);
    list.extend(words);
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 2, 2)[0], 32);
    assert_eq!(pixel32(&rdram, 5, 2)[0], 80);
}

#[test]
fn two_cycle_mode_feeds_the_first_combiner_and_blender_cycle_into_the_second() {
    // Cycle 0 gives PRIM (rgb) and PRIM alpha (D = 3), cycle 1 passes COMBINED (D = 0); the
    // blender (M = memory, 0) scales by alpha 255 -> 31/32: 200 -> 193 in the first cycle. The
    // second cycle's plain alpha blend of a fully opaque pixel is not done (angrylion's
    // partial reject), with or without force blend, so its P passes: 193.
    for force in [1u64 << 14, 0] {
        let (mut rdp, mut rdram) = setup();
        let mut list = colors(
            0xC8C8_C8FF,
            3 << 15 | 3 << 9,
            1 << 52 | 1 << 22 | 1 << 20 | force | NO_RGB_DITHER,
        );
        list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        run(&mut rdp, &mut rdram, &list);
        assert_eq!(pixel32(&rdram, 2, 2)[0], 193, "force blend {force:#x}");
    }
}

#[test]
fn a_one_cycle_texture_rectangle_samples_the_tile() {
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0xF801, 0x07C1, 0x003F, 0xFFFF]);
    let mut list = colors(0, combine1(6, 15, 1, 15), 0);
    // 1 cycle, TEX0 as colour (A = 1.0, C = TEX0): the colour image is 16x16 32 bit.
    list.extend([
        set_image(0x3D, 2, 4, TEX as u64),
        set_tile(0, 2, 1, 0, 0, 0),
        load(0x34, 0, 0, 0, 3 << 2, 0),
        rect_word(0x24, 4 << 2, 1 << 2, 0, 0, 0),
        (1 << 10) << 16, // s = t = 0, dsdx = 1 texel per pixel, dtdy 0
    ]);
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 0, 0)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 1, 0)[..3], [0, 255, 0]);
}

#[test]
fn a_magnified_point_sampled_texture_changes_texel_at_the_texel_edge_not_half_way() {
    // Krom's CombinerOverflow shows each texel 4 pixels wide from the left edge, so the nearest
    // texel is s >> 5 (truncated): at 4 pixels per texel, pixels 0..3 read texel 0.
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0xF801, 0x07C1, 0x003F, 0xFFFF]);
    let mut list = colors(0, combine1(6, 15, 1, 15), NO_RGB_DITHER);
    list.extend([
        set_image(0x3D, 2, 4, TEX as u64),
        set_tile(0, 2, 1, 0, 0, 0),
        load(0x34, 0, 0, 0, 3 << 2, 0),
        rect_word(0x24, 16 << 2, 1 << 2, 0, 0, 0),
        (1 << 8) << 16, // dsdx = a quarter of a texel per pixel
    ]);
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 3, 0)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 4, 0)[..3], [0, 255, 0]);
}

#[test]
fn an_rgba32_load_block_reads_back_with_the_odd_row_swap() {
    let mut tmem = tmem::Tmem::new();
    let mut rdram = vec![0u8; 0x100];
    for (i, b) in rdram.iter_mut().enumerate().take(64) {
        *b = i as u8;
    }
    let image = Image {
        size: 3,
        width: 1,
        addr: 0,
    };
    let tile = Tile {
        format: 0,
        size: 3,
        line: 1,
        ..Tile::default()
    };
    // Rows of 4 texels (2 source words); dxt 0x400 swaps from the second row on.
    tmem.load_block(&image, &rdram.clone().into(), tile, (0, 0, 7), 0x400);
    assert_eq!(tmem.texel(&tile, false, false, 0, 0), [0, 1, 2, 3]);
    assert_eq!(tmem.texel(&tile, false, false, 3, 0), [12, 13, 14, 15]);
    // Row 1 holds source texels 4..7, read back unscrambled.
    assert_eq!(tmem.texel(&tile, false, false, 0, 1), [16, 17, 18, 19]);
    assert_eq!(tmem.texel(&tile, false, false, 3, 1), [28, 29, 30, 31]);
}

// ---- YUV16 textures (nr-qwhh.20) ----

#[test]
fn a_yuv16_texel_pair_shares_its_chroma_and_converts_through_set_convert() {
    // Bytes U, Y0, V, Y1 of one pair (n64brew Set Convert: R = Y + K0*V, G = Y + K1*U + K2*V,
    // B = Y + K3*U with U and V signed around 0x80; the coefficients are K * 2 + 1 over 256).
    let (mut rdp, mut rdram) = setup();
    rdram[TEX..TEX + 8].copy_from_slice(&[0x90, 100, 0x70, 200, 0x80, 50, 0x80, 60]);
    let k = |n: u64| n & 0x1FF;
    let (k0, k1, k2, k3) = (175, k(-43i64 as u64), k(-89i64 as u64), 222);
    let convert = 0x2C << 56 | k0 << 45 | k1 << 36 | k2 << 27 | k3 << 18;
    let mut list = colors(0, combine1(6, 15, 1, 15), NO_RGB_DITHER);
    list.extend([
        convert,
        set_image(0x3D, 2, 4, TEX as u64),
        set_tile(1, 2, 1, 0, 0, 0),
        load(0x34, 0, 0, 0, 3 << 2, 0),
        rect_word(0x24, 4 << 2, 1 << 2, 0, 0, 0),
        (1 << 10) << 16,
    ]);
    run(&mut rdp, &mut rdram, &list);
    // Texel 0: Y 100, U 0x10, V -0x10.
    assert_eq!(pixel32(&rdram, 0, 0)[..3], [78, 106, 128]);
    // Texel 1 has the same chroma and Y 200.
    assert_eq!(pixel32(&rdram, 1, 0)[..3], [178, 206, 228]);
}

#[test]
fn yuv16_converts_only_while_the_first_cycles_bi_lerp_bit_is_clear() {
    // n64brew Set Other Modes: bi_lerp_0 (bit 43) picks the first filter cycle, which 1-cycle
    // mode uses; bi_lerp_1 (bit 42) is the second cycle's.
    let draw = |modes: u64| {
        let (mut rdp, mut rdram) = setup();
        rdram[TEX..TEX + 8].copy_from_slice(&[0x90, 100, 0x70, 200, 0x80, 50, 0x80, 60]);
        let convert = 0x2C << 56 | 175 << 45 | 222 << 18;
        let mut list = colors(0, combine1(6, 15, 1, 15), modes);
        list.extend([
            convert,
            set_image(0x3D, 2, 4, TEX as u64),
            set_tile(1, 2, 1, 0, 0, 0),
            load(0x34, 0, 0, 0, 3 << 2, 0),
            rect_word(0x24, 4 << 2, 1 << 2, 0, 0, 0),
            (1 << 10) << 16,
        ]);
        run(&mut rdp, &mut rdram, &list);
        pixel32(&rdram, 0, 0)[..3].to_vec()
    };
    let converted = draw(0);
    assert_eq!(draw(1 << 42), converted);
    assert_ne!(draw(1 << 43), converted);
}

// ---- texture LOD (nr-qwhh.25) ----

/// A texture triangle (rows 2..5, x 2..5, s = 0 at x = 2, t = 0) stepping `dsdx` texels (s10.5)
/// per pixel, with `max_level` mip levels; tile 0 holds red texels and tile 1 green ones.
fn lod_triangle(other_modes: u64, max_level: u64, dsdx: i64) -> (Rdp, Vec<u8>) {
    lod_triangle_with(
        colors(0, combine1(6, 15, 1, 15), other_modes),
        max_level,
        dsdx,
        None,
    )
}

/// `lod_triangle` with its own register setup and an optional Set Prim Color word on top.
fn lod_triangle_with(
    mut list: Vec<u64>,
    max_level: u64,
    dsdx: i64,
    prim: Option<u64>,
) -> (Rdp, Vec<u8>) {
    let (mut rdp, mut rdram) = setup();
    put16(&mut rdram, TEX, &[0xF801; 4]);
    put16(&mut rdram, TEX + 8, &[0x07C1; 4]);
    put16(&mut rdram, TEX + 16, &[0x003F; 4]);
    list.extend(prim.map(|p| 0x3A << 56 | p));
    for (i, addr) in [TEX, TEX + 8, TEX + 16].into_iter().enumerate() {
        list.extend([
            set_image(0x3D, 2, 4, addr as u64),
            set_tile(0, 2, 1, i as u64, i as u64, 0),
            load(0x34, i as u64, 0, 0, 3 << 2, 0),
        ]);
    }
    let mut words = triangle(0x0A, 0, 24, 8, 8, 2, 0, 6, 0, 6, 0);
    words[0] |= max_level << 51;
    // s at the major edge x = 6 is 4 pixels of steps, so s = 0 at x = 2.
    words.extend([
        ((4 * dsdx) as u64 & 0xFFFF) << 48 | 1 << 16,
        (dsdx as u64 & 0xFFFF) << 48,
        0,
        0,
        0,
        0,
        0,
        0,
    ]);
    list.extend(words);
    run(&mut rdp, &mut rdram, &list);
    (rdp, rdram)
}

const LOD_ON: u64 = 1 << 48;

#[test]
fn a_minified_triangle_samples_the_mip_tile_its_step_selects() {
    // 2 texels per pixel is level 1: tile 1 (green) instead of tile 0 (red).
    let (_, rdram) = lod_triangle(LOD_ON, 3, 64);
    assert_eq!(pixel32(&rdram, 2, 2)[..3], [0, 255, 0]);
    // 4 texels per pixel is level 2: tile 2 (blue).
    let (_, rdram) = lod_triangle(LOD_ON, 3, 128);
    assert_eq!(pixel32(&rdram, 2, 2)[..3], [0, 0, 255]);
}

#[test]
fn without_texture_lod_the_base_tile_is_sampled_whatever_the_step() {
    let (_, rdram) = lod_triangle(0, 3, 64);
    assert_eq!(pixel32(&rdram, 2, 2)[..3], [255, 0, 0]);
}

#[test]
fn a_distant_triangle_samples_the_last_level_tile() {
    // 8 texels per pixel is level 3, past max level 1: tile 1.
    let (_, rdram) = lod_triangle(LOD_ON, 1, 256);
    assert_eq!(pixel32(&rdram, 2, 2)[..3], [0, 255, 0]);
}

/// RGB C = LOD fraction (13), A = 1.0: the pixel's red is the fraction itself.
fn lod_fraction_pixel(other_modes: u64, dsdx: i64, prim: Option<u64>) -> u8 {
    let list = colors(0, combine1(6, 15, 13, 15), other_modes);
    let (_, rdram) = lod_triangle_with(list, 3, dsdx, prim);
    pixel32(&rdram, 2, 2)[0]
}

#[test]
fn a_combiner_that_reads_the_lod_fraction_gets_it_computed_even_without_texture_lod() {
    // Detail (bit 50), tex_lod off: a magnified pixel (half a texel per pixel) has fraction
    // lod * 8 = 128; without detail the fraction of a magnified pixel is 0 (max level 3).
    assert_eq!(lod_fraction_pixel(1 << 50, 16, None), 128);
    assert_eq!(lod_fraction_pixel(0, 16, None), 0);
}

#[test]
fn sharpen_makes_the_fraction_negative_and_min_level_floors_it() {
    // Sharpen (bit 49): 128 - 256 = -128, which the combiner's C input reads as -0.5.
    assert_eq!(lod_fraction_pixel(1 << 49, 16, None), 0);
    // Detail with a min level of 20 (Set Prim Color bits 44:40) floors a 4/32 texel step.
    assert_eq!(lod_fraction_pixel(1 << 50, 4, Some(20 << 40)), 160);
}

/// Draws one 1-cycle flat triangle with the given extra commands and combine fields, returns the
/// RGB of its pixel (2, 2).
fn combined_pixel(extra: &[u64], combine: u64) -> [u8; 3] {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0x0000_00FF, combine, NO_RGB_DITHER);
    list.extend_from_slice(extra);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 2, 2)[..3].try_into().unwrap()
}

#[test]
fn convert_k5_is_the_c_input_as_a_signed_9_bit_value() {
    // (1.0 - 0) * K5 + 0: 200 stays, 300 saturates, 0x1E0 is -32 and wraps to black.
    for (k5, want) in [(200u64, 200u8), (300, 255), (0x1E0, 0)] {
        let got = combined_pixel(&[0x2C << 56 | k5], combine1(6, 15, 15, 7));
        assert_eq!(got, [want; 3], "K5 {k5}");
    }
}

#[test]
fn convert_k4_is_the_b_input() {
    // (1.0 - K4) * PRIM alpha (255) + 0 = (256 - 100) * 255 >> 8.
    let got = combined_pixel(&[0x2C << 56 | 100 << 9], combine1(6, 7, 10, 7));
    assert_eq!(got, [155; 3]);
}

#[test]
fn key_scale_is_the_c_input_per_channel() {
    // Set Key R (0x2B): scale R 77 | Set Key GB (0x2A): scale G 88, scale B 99; (1.0 - 0) * scale.
    let keys = [0x2B << 56 | 77, 0x2A << 56 | 88 << 16 | 99];
    assert_eq!(combined_pixel(&keys, combine1(6, 15, 6, 7)), [77, 88, 99]);
}

#[test]
fn key_center_is_the_b_input_per_channel() {
    // Set Key R (0x2B): centre R 100 | Set Key GB (0x2A): centre G 50, centre B 0; (1.0 - centre) * 255 >> 8.
    let keys = [0x2B << 56 | 100 << 8, 0x2A << 56 | 50 << 24];
    assert_eq!(
        combined_pixel(&keys, combine1(6, 6, 10, 7)),
        [155, 205, 255]
    );
}

// ---- anti-aliasing coverage and edge blending (nr-qwhh.26) ----

/// The 45-degree triangle of the tests below: left edge x = 2, right edge from (6, 2) down-left.
/// On row 2 its right edge runs 6, 5.75, 5.5, 5.25 over the sub-scanlines, so pixel (5, 2) has 4 of
/// its 8 samples covered (sub-scanline 0's both, 1's and 2's one each, 3's none) and pixels 2 to 4
/// all 8.
fn slanted() -> Vec<u64> {
    triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0)
}

const RED: u32 = 0xFF00_00FF;

#[test]
fn a_triangle_stores_its_coverage_in_the_top_alpha_bits_of_a_32_bit_pixel() {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(RED, combine1(15, 15, 0, 3), 0);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    // CVG_DEST clamp without blending stores the count minus one: 8 -> 7, 4 -> 3.
    assert_eq!(pixel32(&rdram, 3, 2), [255, 0, 0, 7 << 5]);
    assert_eq!(pixel32(&rdram, 5, 2), [255, 0, 0, 3 << 5]);
}

#[test]
fn the_rgb_dither_rounds_a_32_bit_pixel_up_to_a_multiple_of_8() {
    // angrylion-rdp-plus `blender_1cycle`: the dither does not look at the colour image's size.
    // A channel whose low three bits exceed the pattern's value at the pixel goes up (nr-16vg).
    let magic = [0u8, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
    let bayer = [0u8, 4, 1, 5, 4, 0, 5, 1, 3, 7, 2, 6, 7, 3, 6, 2];
    // Select 2 is noise, which is not modelled (its case changes once it is); 3 is off.
    for (sel, pattern) in [(0u64, Some(magic)), (1, Some(bayer)), (2, None), (3, None)] {
        let (mut rdp, mut rdram) = setup();
        // Red is just below the clamp, green goes up where the pattern is under 4.
        let mut list = colors(0xF96C_00FF, combine1(15, 15, 0, 3), sel << 38);
        // Columns and rows 2..6: all sixteen places of the 4x4 pattern.
        list.extend(triangle(0x08, 0, 24, 24, 8, 2, 0, 6, 0, 2, 0));
        run(&mut rdp, &mut rdram, &list);
        for (x, y) in (2..6).flat_map(|y| (2..6).map(move |x| (x, y))) {
            let d = pattern.map(|p| p[(y & 3) * 4 + (x & 3)]);
            let red = if d.is_some_and(|d| d < 1) { 255 } else { 0xF9 };
            let green = if d.is_some_and(|d| d < 4) { 0x70 } else { 0x6C };
            assert_eq!(
                pixel32(&rdram, x, y)[..3],
                [red, green, 0],
                "select {sel} ({x}, {y})"
            );
        }
    }
}

#[test]
fn a_16_bit_pixel_keeps_its_coverage_in_its_lowest_bit_and_two_hidden_bits() {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(RED, combine1(15, 15, 0, 3), 0);
    list[1] = set_image(0x3F, 2, 16, FB as u64);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    let hidden = |x: usize, y: usize| rdp.hidden.borrow()[(FB as usize + (y * 16 + x) * 2) / 2];
    assert_eq!((pixel16(&rdram, 3, 2, 16) & 1, hidden(3, 2)), (1, 3), "7");
    assert_eq!((pixel16(&rdram, 5, 2, 16) & 1, hidden(5, 2)), (0, 3), "3");
}

#[test]
fn an_edge_pixel_blends_with_memory_by_the_stored_coverage_under_aa_en() {
    let (mut rdp, mut rdram) = setup();
    // Memory is blue with coverage 1: coverage 4 + 1 does not overflow, so the edge blends. The
    // blender takes P = combiner, A = combiner alpha, M = memory, B = memory alpha.
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 200, 1 << 5]);
    }
    let modes = 1 << 3 | 1 << 6 | 1 << 22 | 1 << 18; // AA_EN, image read, M = memory, B = memory a
    let mut list = colors(RED, combine1(15, 15, 0, 3) | 3, modes | NO_RGB_DITHER);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    // With no Z compare the memory's weight of 4 is shifted right by 4, leaving the 3 that is
    // always set: weights 28 (pixel) and 4 (memory), divided by 32 (nr-ybzm).
    let edge = pixel32(&rdram, 5, 2);
    assert!((edge[0] as i32 - 223).abs() <= 3, "{edge:?}");
    assert!((edge[2] as i32 - 25).abs() <= 3, "{edge:?}");
    assert_eq!(edge[3], 5 << 5, "the sum of the two coverages is stored");
    // An interior pixel overflows the stored coverage and replaces the memory.
    assert_eq!(pixel32(&rdram, 3, 2), [255, 0, 0, 7 << 5]);
}

#[test]
fn color_on_cvg_keeps_the_memory_colour_until_the_coverage_overflows() {
    let (mut rdp, mut rdram) = setup();
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 200, 1 << 5]);
    }
    let modes = 1 << 3 | 1 << 6 | 1 << 7 | 1 << 22 | 1 << 18 | 2 << 8; // + COLOR_ON_CVG, CVG_DEST zap
    let mut list = colors(RED, combine1(15, 15, 0, 3) | 3, modes);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(
        pixel32(&rdram, 5, 2),
        [0, 0, 200, 7 << 5],
        "memory colour, coverage zapped"
    );
    assert_eq!(
        pixel32(&rdram, 3, 2)[..3],
        [255, 0, 0],
        "overflowed: the new colour"
    );
}

#[test]
fn alpha_cvg_select_makes_the_coverage_the_alpha() {
    let (mut rdp, mut rdram) = setup();
    // Alpha compare against 200: the interior's alpha is 8 << 5 (255), the edge pixel's 4 << 5.
    let mut list = colors(RED, combine1(15, 15, 0, 3), 1 << 13 | 1);
    list.push(0x39 << 56 | 0xC8);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 3, 2)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 5, 2), [0; 4], "alpha 128 fails the compare");
}

#[test]
fn cvg_times_alpha_scales_the_stored_coverage_by_the_alpha() {
    let (mut rdp, mut rdram) = setup();
    // Alpha 128 of a full pixel: (128 * 8 + 4) >> 3 = 128, coverage 128 >> 5 = 4, stored 3.
    let mut list = colors(0xFF00_0080, combine1(15, 15, 0, 3) | 3, 1 << 12);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 3, 2)[3], 3 << 5);
}

#[test]
fn without_aa_en_a_pixel_is_drawn_by_one_sample_not_by_any() {
    let (mut rdp, mut rdram) = setup();
    // The right edge moves right going down: row 2's sub-scanlines end at 6, 6.25, 6.5, 6.75.
    // Pixel 6 has samples covered by sub-scanlines 1 to 3 but not sub-scanline 0's, the one
    // sample that decides without AA_EN: it stays empty, as does pixel 7 on row 3.
    let mut list = colors(RED, combine1(15, 15, 0, 3), 0);
    list.extend(triangle(0x08, 0, 24, 24, 8, 2, 0, 6, 1, 2, 0));
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 5, 2)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 6, 2), [0; 4]);
    assert_eq!(pixel32(&rdram, 6, 3)[..3], [255, 0, 0]);
    assert_eq!(pixel32(&rdram, 7, 3), [0; 4]);
}

#[test]
fn a_fill_rectangle_rewrites_the_hidden_coverage_bits_of_16_bit_pixels() {
    let (mut rdp, mut rdram) = setup();
    let hidden =
        |rdp: &Rdp, x: usize, y: usize| rdp.hidden.borrow()[(FB as usize + (y * 16 + x) * 2) / 2];
    // Frame 1: an edge pixel stores coverage 3 (hidden bits 3 here, LSB 0); give it hidden 0 by
    // storing coverage 4 instead through a second pass would need blending, so pin the fill: it
    // clears the pixel to a colour whose lowest bit is set, and that means full coverage.
    let mut list = colors(RED, combine1(15, 15, 0, 3), 0);
    list[1] = set_image(0x3F, 2, 16, FB as u64);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    rdp.hidden.borrow_mut()[(FB as usize + (2 * 16 + 5) * 2) / 2] = 0;
    // Fill the whole image with 0x0001_0001 (lowest bit set), then 0 (clear).
    let fill = |color: u64| {
        vec![
            modes(3, 0),
            0x37 << 56 | color,
            rect_word(0x36, 16 << 2, 16 << 2, 0, 0, 0),
        ]
    };
    run(&mut rdp, &mut rdram, &fill(0x0001_0001));
    assert_eq!(hidden(&rdp, 5, 2), 3);
    run(&mut rdp, &mut rdram, &fill(0));
    assert_eq!(hidden(&rdp, 5, 2), 0);
}

/// Two triangles sharing a slanted edge under force blend: the seam pixel of each row belongs to
/// one triangle (without AA_EN a pixel is written on the row's first sample only, angrylion-rdp-plus
/// `cvbit`), so it is blended once, not twice (nr-qwhh.22).
#[test]
fn shared_edge_under_force_blend_is_blended_once() {
    let (mut rdp, mut rdram) = setup();
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 200, 0xE0]);
    }
    let modes = 1 << 14 | 1 << 6 | 1 << 22; // force blend, image read, M = memory
    let mut list = colors(0xFC00_0080, combine1(15, 15, 0, 3) | 3, modes);
    // The left triangle's right edge and the right triangle's left edge are the same line,
    // x = 4 at row 2 sloping one pixel right per row.
    list.extend(triangle(0x08, 0, 24, 24, 8, 2, 0, 4, 1, 2, 0));
    list.extend(triangle(0x08, 1, 24, 24, 8, 10, 0, 4, 1, 10, 0));
    run(&mut rdp, &mut rdram, &list);
    for (x, y) in [(4, 2), (5, 3), (6, 4), (7, 5)] {
        let px = pixel32(&rdram, x, y);
        assert!((px[0] as i32 - 126).abs() <= 8, "seam ({x},{y}) {px:?}");
    }
}

// ---- Z compression and z_mode (nr-qwhh.23) ----

#[test]
fn the_depth_format_compresses_18_bits_to_an_exponent_and_an_11_bit_mantissa() {
    use super::pipeline::{z_compress, z_decompress};
    // (18-bit z, 14-bit code): exponent bands 0x00000.., 0x20000.., 0x30000.., ..., 0x3F800...
    for (z, code) in [
        (0u32, 0u16),
        (0x1FFFF, 0x7FF),
        (0x20000, 1 << 11),
        (0x2FFFF, 1 << 11 | 0x7FF),
        (0x30000, 2 << 11),
        (0x3F000, 6 << 11),
        (0x3F800, 7 << 11),
        (0x3FFFF, 7 << 11 | 0x7FF),
    ] {
        assert_eq!(z_compress(z), code, "compress {z:#x}");
    }
    assert_eq!(
        z_decompress(0x7FF),
        0x1FFC0,
        "the lowest bits of the first band are lost"
    );
    assert_eq!(z_decompress(7 << 11 | 0x7FF), 0x3FFFF);
    assert_eq!(z_decompress(1 << 11 | 5), 0x20000 + (5 << 5));
}

/// Draws a Z-buffered triangle of z (16-bit whole part) and dzdy `dzdy` (z32 units, flat in x so every pixel has depth `z`) over a Z buffer
/// holding `old` (18-bit) with the given z_mode; true if it drew.
fn z_mode_draws(mode: u64, old: u32, z: u64, dzdy: u64) -> bool {
    let (mut rdp, mut rdram) = setup();
    let word = (super::pipeline::z_compress(old) << 2).to_be_bytes();
    for px in rdram[0x6000..0x6000 + 16 * 16 * 2].chunks_mut(2) {
        px.copy_from_slice(&word);
    }
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 4 | mode << 10);
    list.push(0x3E << 56 | 0x6000);
    list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    list.extend([z << 48, dzdy]);
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 2, 2)[0] == 255
}

#[test]
fn fully_covered_opaque_and_transparent_surfaces_draw_only_in_front_of_the_buffer() {
    // The buffer holds z 100 in 15.3 (800), stored as 768.
    for mode in [0, 1, 2] {
        assert!(z_mode_draws(mode, 800, 95, 0), "mode {mode}: nearer");
        assert!(!z_mode_draws(mode, 800, 96, 0), "mode {mode}: as near");
        assert!(!z_mode_draws(mode, 800, 101, 0), "mode {mode}: farther");
    }
}

#[test]
fn a_decal_surface_draws_only_within_dz_of_the_buffer_either_side() {
    assert!(z_mode_draws(3, 800, 100, 0x10_0000), "coplanar");
    assert!(z_mode_draws(3, 800, 108, 0x10_0000), "slightly behind");
    assert!(!z_mode_draws(3, 800, 140, 0x10_0000), "far behind");
    assert!(
        !z_mode_draws(3, 800, 60, 0x10_0000),
        "in front: a decal does not cut through"
    );
}

/// Whether a flat decal at 18-bit depth `0x38010` draws over a Z buffer that `prepare` left holding
/// `0x38000` (the word `0x6000`, exponent 3, where the stored dz is not widened). It does when the
/// stored dz code is 3, 16 units being inside 8 dz of 8, and not when the code is 0.
fn decal_just_behind_draws(prepare: impl FnOnce(&mut Rdp, &mut [u8])) -> bool {
    let (mut rdp, mut rdram) = setup();
    prepare(&mut rdp, &mut rdram);
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 4 | 3 << 10);
    list.push(0x3E << 56 | 0x6000);
    list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    list.extend([0x7002u64 << 48, 0]);
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 2, 2)[0] == 255
}

/// A Fill Rectangle over the 16x16 Z buffer at 0x6000 taken as a colour image of `size`.
fn fill_z_buffer(rdp: &mut Rdp, rdram: &mut [u8], size: u64, color: u64) {
    let width = if size == 3 { 8 } else { 16 };
    let list = [
        set_image(0x3F, size, width, 0x6000),
        scissor(0, 0, 64, 64),
        modes(3, 0),
        0x37 << 56 | color,
        rect_word(0x36, (width - 1) << 2, 15 << 2, 0, 0, 0),
    ];
    run(rdp, rdram, &list);
}

#[test]
fn a_z_word_the_rdp_never_wrote_takes_its_hidden_bits_from_its_lowest_bit() {
    // angrylion-rdp-plus `rdram_read_pair16`: the CPU clears the buffer, so the dz code is 0.
    assert!(!decal_just_behind_draws(|_, rdram| {
        for px in rdram[0x6000..0x6000 + 16 * 16 * 2].chunks_mut(2) {
            px.copy_from_slice(&0x6000u16.to_be_bytes());
        }
    }));
}

#[test]
fn a_32_bit_fill_of_the_z_buffer_sets_the_hidden_bits_of_both_halfwords() {
    // angrylion-rdp-plus `fbfill_32`: odd words first leave the hidden bits set, then the clear.
    assert!(!decal_just_behind_draws(|rdp, rdram| {
        fill_z_buffer(rdp, rdram, 2, 0x0001_0001);
        fill_z_buffer(rdp, rdram, 3, 0x6000_6000);
    }));
}

#[test]
fn a_32_bit_fill_gives_each_halfword_the_hidden_bits_of_its_own_lowest_bit() {
    // angrylion-rdp-plus `fbfill_32`.
    let (mut rdp, mut rdram) = setup();
    fill_z_buffer(&mut rdp, &mut rdram, 3, 0x6001_6000);
    assert_eq!(rdp.hidden.borrow()[0x3000..0x3004], [3, 0, 3, 0]);
}

/// The low two bits of the Z buffer word a depth triangle with these slopes (s15.16) leaves at
/// (2, 2): the high half of its 4-bit dz code (angrylion-rdp-plus `z_store`; the low half goes to
/// the hidden bits).
fn stored_dz_bits(dzdx: i32, dzdy: i32) -> u16 {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5);
    list.push(0x3E << 56 | 0x6000);
    list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    list.extend([
        100u64 << 48 | u64::from(dzdx as u32),
        u64::from(dzdy as u32),
    ]);
    run(&mut rdp, &mut rdram, &list);
    let at = 0x6000 + (2 * 16 + 2) * 2;
    u16::from_be_bytes([rdram[at], rdram[at + 1]]) & 3
}

#[test]
fn a_z_update_stores_the_high_bits_of_a_triangles_dz_code() {
    // The code is the bit length of |dzdx| + |dzdy| in whole depth units, at most 15; a negative
    // slope's integer part is complemented, not negated (angrylion-rdp-plus `normalize_dzpix`).
    assert_eq!(stored_dz_bits(0, 0), 0, "code 0");
    assert_eq!(stored_dz_bits(0, 4 << 16), 0, "sum 4, code 3");
    assert_eq!(stored_dz_bits(8 << 16, 0), 1, "sum 8, code 4");
    assert_eq!(stored_dz_bits(-8 << 16, 0), 0, "sum 7, code 3");
    assert_eq!(stored_dz_bits(0, 0x80 << 16), 2, "sum 128, code 8");
    assert_eq!(stored_dz_bits(0, 0x800 << 16), 3, "sum 2048, code 12");
    let steepest = 0x7FFF << 16;
    assert_eq!(stored_dz_bits(steepest, steepest), 3, "capped at code 15");
}

#[test]
fn a_z_update_stores_the_compressed_depth() {
    let (mut rdp, mut rdram) = setup();
    // z 100 is 800 in 15.3 (18 bits): band 0, mantissa 800 >> 6 = 12.
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5);
    list.push(0x3E << 56 | 0x6000);
    list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    list.extend([100u64 << 48, 0]);
    run(&mut rdp, &mut rdram, &list);
    let at = 0x6000 + (2 * 16 + 2) * 2;
    assert_eq!(u16::from_be_bytes([rdram[at], rdram[at + 1]]), 12 << 2);
}

#[test]
fn a_primitive_depth_is_a_15_3_depth_with_its_dz_in_integer_units() {
    // Z source primitive (bit 2), Z update. Set Primitive Depth: z 100 and a dz.
    let word = |dz: u64| {
        let (mut rdp, mut rdram) = setup();
        let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
        list.push(0x3E << 56 | 0x6000);
        list.push(0x2E << 56 | 100 << 16 | dz);
        list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
        run(&mut rdp, &mut rdram, &list);
        let at = 0x6000 + (2 * 16 + 2) * 2;
        u16::from_be_bytes([rdram[at], rdram[at + 1]])
    };
    // dz 4 is code 2, whose high bits are 0; dz 16 is code 4.
    assert_eq!(word(4), 12 << 2);
    assert_eq!(word(16), 12 << 2 | 1);
    // A dz that is no power of two: the code is the OR of its set bits' positions, here 8 | 4
    // (angrylion-rdp-plus `dz_compress`).
    assert_eq!(word(0x110), 12 << 2 | 3);
}

#[test]
fn a_flat_decal_at_the_depth_of_its_surface_survives_the_formats_truncation() {
    // The surface at z 100 (800) is stored as 768: the band's step is 64.
    assert!(z_mode_draws(3, 800, 100, 0));
}

#[test]
fn a_primitive_dz_keeps_only_its_highest_bit_like_a_triangles() {
    // Interpenetrating, buffer 768, primitive z 101 (808): dz 5 is 4 (32 in 15.3), so 40 behind fails.
    let (mut rdp, mut rdram) = setup();
    let word = (super::pipeline::z_compress(768) << 2).to_be_bytes();
    for px in rdram[0x6000..0x6000 + 16 * 16 * 2].chunks_mut(2) {
        px.copy_from_slice(&word);
    }
    let modes = 1 << 4 | 1 << 2 | 1 << 10;
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), modes);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | 101 << 16 | 5);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 2, 2)[0], 0);
}

/// One row, x 2..=5, of a 2-cycle triangle whose first blender cycle returns memory red / 32 and
/// whose second passes it on, over a background whose red is 32 times the column.
fn two_cycle_memory_row(flip: u64) -> [u8; 4] {
    let (mut rdp, mut rdram) = setup();
    for (i, px) in rdram[FB as usize..FB as usize + 16 * 16 * 4]
        .chunks_mut(4)
        .enumerate()
    {
        px.copy_from_slice(&[(i % 8) as u8 * 32, 0, 0, 0xE0]);
    }
    // 2-cycle, force blend, image read, first cycle M = memory.
    let modes = 1 << 52 | 1 << 14 | 1 << 6 | 1 << 22 | NO_RGB_DITHER;
    let mut list = colors(0x0000_00FF, combine1(15, 15, 0, 3) | 3, modes);
    let (major, minor) = if flip == 1 { (2, 6) } else { (6, 2) };
    list.extend(triangle(
        0x08, flip, 12, 12, 8, minor, 0, major, 0, minor, 0,
    ));
    run(&mut rdp, &mut rdram, &list);
    [2, 3, 4, 5].map(|x| pixel32(&rdram, x, 2)[0])
}

#[test]
fn the_first_blender_cycle_of_2_cycle_mode_reads_the_previous_pixels_memory_colour() {
    // The console's blender gets the current pixel's memory colour only in its second cycle; the
    // first still holds the one of the pixel processed before (angrylion-rdp-plus
    // `pre_memory_color`). A span runs away from its major edge. Left to right, pixel 2 is the first
    // ever read and sees the reset register.
    assert_eq!(two_cycle_memory_row(1), [0, 2, 3, 4], "left to right");
    // Right to left the span starts on the uncovered pixel 6 of the edge, which is read too.
    assert_eq!(two_cycle_memory_row(0), [3, 4, 5, 6], "right to left");
}

/// 2-cycle, force blend: the first cycle returns the memory colour as it is (A = 0, B = 1), the
/// second passes it on.
const FIRST_CYCLE_IS_MEMORY: u64 = 1 << 52 | 1 << 14 | 3 << 26 | 1 << 22 | 2 << 18;

/// Draws x 2..=5 of row 2 left to right with `modes` and `prim`, over a background whose red is 32
/// times the column; `before` runs first in the same list.
fn row_over_columns(before: &[u64], prim: u32, modes: u64) -> [u8; 4] {
    let (mut rdp, mut rdram) = setup();
    for (i, px) in rdram[FB as usize..FB as usize + 16 * 16 * 4]
        .chunks_mut(4)
        .enumerate()
    {
        px.copy_from_slice(&[(i % 8) as u8 * 32, 0, 0, 0xE0]);
    }
    let mut list = colors(prim, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x39 << 56 | 132); // blend alpha, the alpha compare threshold
    list.extend_from_slice(before);
    list.push(0x2F << 56 | modes);
    list.extend(triangle(0x08, 1, 12, 12, 8, 6, 0, 2, 0, 6, 0));
    run(&mut rdp, &mut rdram, &list);
    [2, 3, 4, 5].map(|x| pixel32(&rdram, x, 2)[0])
}

#[test]
fn a_pixel_alpha_compare_rejects_still_hands_its_memory_colour_on() {
    // The magic dither of row 2 adds 2, 4, 3, 5 to alpha 128, so x 2 and 4 are rejected and keep
    // their background; x 3 and 5 show the memory colour read for them.
    let modes = FIRST_CYCLE_IS_MEMORY | 1 << 6 | 1;
    assert_eq!(row_over_columns(&[], 0x80, modes), [64, 64, 128, 128]);
}

#[test]
fn without_image_read_the_memory_colour_register_keeps_its_colour() {
    // A first row with image read leaves the colour of column 6 (red 192, the uncovered pixel at
    // the span's end) in the register; the same drawn again without image read does not overwrite it.
    let mut before = vec![0x2F << 56 | FIRST_CYCLE_IS_MEMORY | 1 << 6];
    before.extend(triangle(0x08, 1, 16, 16, 12, 6, 0, 2, 0, 6, 0));
    assert_eq!(
        row_over_columns(&before, 0xFF, FIRST_CYCLE_IS_MEMORY),
        [192; 4]
    );
}

// ---- alpha dither on the blender's alpha (nr-no02) ----

#[test]
fn the_alpha_dither_is_added_to_the_alpha_the_blender_multiplies_by() {
    // White force-blended over black is (255 * a) >> 5 with `a` the top five bits of the combiner
    // alpha (A select 0) or shade alpha (2). With RGB dither off the alpha pattern is bayer,
    // whose values at pixels (2, 2) and (3, 2) are 2 and 6.
    let blend = |alpha: u32, a_sel: u64, extra: u64| {
        let (mut rdp, mut rdram) = setup();
        let modes = 1 << 14 | 1 << 6 | 1 << 22 | a_sel << 26 | extra | NO_RGB_DITHER;
        let mut list = colors(0xFFFF_FF00 | alpha, combine1(15, 15, 0, 3) | 3, modes);
        let mut tri = triangle(0x0C, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0);
        tri.extend([alpha as u64, 0, 0, 0, 0, 0, 0, 0]);
        list.extend(tri);
        run(&mut rdp, &mut rdram, &list);
        [pixel32(&rdram, 2, 2)[0], pixel32(&rdram, 3, 2)[0]]
    };
    // 0x85: + 2 = 0x87 (step 16), + 6 = 0x8B (step 17).
    for a_sel in [0, 2] {
        assert_eq!(blend(0x85, a_sel, 0), [127, 135], "A select {a_sel}");
        assert_eq!(blend(0x85, a_sel, 3 << 36), [127, 127], "A select {a_sel}");
    }
    // A sum past 255 stays 255.
    assert_eq!(blend(0xFF, 0, 0), [255, 255]);
}

#[test]
fn alpha_cvg_select_alpha_is_not_dithered() {
    let (mut rdp, mut rdram) = setup();
    // Coverage 8 is alpha 255 and coverage 4 is 128: 128 against a threshold of 129 fails in
    // every pixel, whatever the dither.
    let mut list = colors(RED, combine1(15, 15, 0, 3), 1 << 13 | 1);
    list.push(0x39 << 56 | 129);
    list.extend(slanted());
    run(&mut rdp, &mut rdram, &list);
    assert_eq!(pixel32(&rdram, 5, 2), [0; 4]);
}

/// A fill of the 4x2 pixels at FB with 0xFFFF, then Sync Full.
fn fill_list() -> [u64; 6] {
    [
        set_image(0x3F, 2, 4, u64::from(FB)),
        scissor(0, 0, 16, 8),
        modes(3, 0),
        0x37 << 56 | 0xFFFF_FFFF,
        rect_word(0x36, 12, 4, 0, 0, 0),
        0x29 << 56,
    ]
}

#[test]
fn a_capture_holds_rdram_from_before_the_first_command_and_from_after_sync_full() {
    let (mut rdp, mut rdram) = setup();
    rdp.capture_first_list();
    run(&mut rdp, &mut rdram, &fill_list());
    let capture = rdp.take_capture().expect("a Sync Full ran");
    assert_eq!(capture.commands, fill_list());
    assert_eq!(pixel16(&capture.rdram_before, 0, 0, 4), 0);
    assert_eq!(pixel16(&capture.rdram_after, 0, 0, 4), 0xFFFF);
    assert_eq!(capture.rdram_after.len(), rdram.len());
}

#[test]
fn a_capture_records_every_word_of_a_command_that_has_several() {
    let (mut rdp, mut rdram) = setup();
    rdp.capture_first_list();
    // A Texture Rectangle is two words.
    let commands = [
        rect_word(0x24, 0, 0, 0, 0, 0),
        0x0123_4567_89AB_CDEF,
        0x29 << 56,
    ];
    run(&mut rdp, &mut rdram, &commands);
    assert_eq!(
        rdp.take_capture().expect("a Sync Full ran").commands,
        commands
    );
}

#[test]
fn a_capture_is_not_given_out_before_a_sync_full_and_ends_at_the_first_one() {
    let (mut rdp, mut rdram) = setup();
    rdp.capture_first_list();
    run(&mut rdp, &mut rdram, &[0x27 << 56]);
    assert!(rdp.take_capture().is_none());
    run(&mut rdp, &mut rdram, &[0x29 << 56, 0x28 << 56, 0x29 << 56]);
    let capture = rdp.take_capture().expect("a Sync Full ran");
    assert_eq!(capture.commands, [0x27 << 56, 0x29 << 56]);
}

/// The 16-bit whole depth the depth-test cases sit at: far enough that the Z buffer's format keeps
/// it exactly and its stored dz is not widened.
const BASE_Z: u64 = 0x7800;

/// Writes `old` with the 4-bit dz code `code` to the Z buffer through the RDP, then draws green over
/// it in `z_mode` with a triangle at depth `z` whose dzdy is `dzdy` (s15.16); true if it drew.
/// Both triangles fill their pixels on a full memory coverage, so the coverage overflows.
fn depth_draws(old: u64, code: u32, mode: u64, z: u64, dzdy: u64, extra: u64) -> bool {
    let (mut rdp, mut rdram) = setup();
    // Set Primitive Depth with Z update: the buffer's depth and dz.
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | old << 16 | 1 << code);
    list.extend(triangle(0x08, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    // The combiner's alpha is the primitive's, full.
    list.extend(colors(
        0x00FF_00FF,
        combine1(15, 15, 0, 3) | 3,
        1 << 4 | mode << 10 | extra,
    ));
    list.extend(triangle(0x09, 0, 24, 8, 8, 2, 0, 6, -1, 6, 0));
    list.extend([z << 48, dzdy]);
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 2, 2)[1] == 255
}

// The cases below are angrylion-rdp-plus `z_compare`'s (nr-lvfj).

#[test]
fn the_z_buffers_stored_dz_widens_the_tolerance() {
    // Code 8 is a dz of 256 whole depth units.
    assert!(depth_draws(BASE_Z, 8, 3, BASE_Z + 200, 0, 0));
    assert!(!depth_draws(BASE_Z, 0, 3, BASE_Z + 200, 0, 0));
}

#[test]
fn a_triangles_compared_dz_is_the_power_of_two_above_its_slope_sum() {
    // A slope sum of 16 compares with 32.
    assert!(depth_draws(BASE_Z, 0, 3, BASE_Z + 24, 16 << 16, 0));
    assert!(!depth_draws(BASE_Z, 0, 3, BASE_Z + 40, 16 << 16, 0));
}

#[test]
fn the_low_two_bits_of_the_stored_dz_code_are_read_back() {
    // Code 5 is 32: the Z buffer word holds its high bits, the hidden bits its low ones.
    assert!(depth_draws(BASE_Z, 5, 3, BASE_Z + 24, 0, 0));
    assert!(!depth_draws(BASE_Z, 5, 3, BASE_Z + 40, 0, 0));
}

#[test]
fn a_fully_covered_opaque_pixel_must_be_strictly_in_front() {
    assert!(!depth_draws(BASE_Z, 0, 0, BASE_Z, 0, 0));
    assert!(depth_draws(BASE_Z, 0, 0, BASE_Z - 1, 0, 0));
}

#[test]
fn an_interpenetrating_pixel_keeps_the_coverage_its_depth_in_front_amounts_to() {
    // Anti-aliasing (bit 3), so a coverage of none draws nothing. In front by one unit, the two
    // depths divided by the dz of 256 differ by none at BASE_Z + 8 and by one at BASE_Z.
    assert!(!depth_draws(BASE_Z + 8, 8, 1, BASE_Z + 7, 0, 1 << 3));
    assert!(depth_draws(BASE_Z, 8, 1, BASE_Z - 1, 0, 1 << 3));
}

#[test]
fn the_stored_dz_of_a_near_surface_is_widened() {
    // At 0x100 the format holds depth coarsely: a stored dz of 1 compares as 16.
    assert!(depth_draws(0x100, 0, 3, 0x100 + 12, 0, 0));
    assert!(!depth_draws(0x100, 0, 3, 0x100 + 20, 0, 0));
}

#[test]
fn a_decal_draws_nothing_over_a_cleared_z_buffer() {
    // The largest depth the buffer holds, as a clear leaves it.
    assert!(!z_mode_draws(3, 0x3FFFF, 0x7FFF, 0));
    assert!(z_mode_draws(0, 0x3FFFF, 0x7FFF, 0));
}

#[test]
fn coverage_times_alpha_settles_the_overflow_the_depth_test_uses() {
    // CVG_TIMES_ALPHA (bit 12): the coverage, so the overflow, is known after the combiner, and
    // an equal depth on an overflowing pixel is then rejected.
    assert!(!depth_draws(BASE_Z, 0, 0, BASE_Z, 0, 1 << 12));
    assert!(depth_draws(BASE_Z, 0, 0, BASE_Z - 1, 0, 1 << 12));
}

/// A half covered pixel drawn in `mode`, anti-aliased, over a black memory pixel of no coverage, at
/// depth `z` over BASE_Z stored with dz code `code`. The blender takes the memory colour for a
/// blended pixel, so a rejected pixel is all zero, a blended one black with a coverage, and one drawn
/// as it is green.
fn edge_pixel(mode: u64, code: u32, z: u64) -> [u8; 4] {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | BASE_Z << 16 | 1 << code);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    rdram[FB as usize..FB as usize + 16 * 16 * 4].fill(0);
    // Z compare, anti-aliasing, image read, M = memory with an alpha of 0 for the pixel.
    let modes = 1 << 4 | 1 << 3 | 1 << 6 | 1 << 22 | mode << 10;
    let mut list = colors(0x00FF_00FF, combine1(15, 15, 0, 3), modes);
    list.push(0x3E << 56 | 0x6000);
    let mut edge = rect_triangle(1, 14);
    edge[2] += 0x8000 << 32;
    edge[0] |= 0x09 << 56;
    list.extend(edge);
    list.extend([z << 48, 0]);
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 1, 2)
}

/// A flat triangle from column `left` to column `right`, rows 2..6.
fn rect_triangle(left: i64, right: i64) -> Vec<u64> {
    triangle(0x08, 1, 24, 24, 8, right, 0, left, 0, right, 0)
}

#[test]
fn an_edge_pixel_draws_behind_the_buffer_within_dz_and_blends() {
    let blended = |p: [u8; 4]| p[1] == 0 && p[3] != 0;
    for mode in [0, 1] {
        // Behind by 100 with a stored dz of 256: nearer, and blended with memory.
        assert!(blended(edge_pixel(mode, 8, BASE_Z + 100)), "mode {mode}");
        // Behind by more than the dz: rejected.
        assert_eq!(edge_pixel(mode, 0, BASE_Z + 100), [0; 4], "mode {mode}");
        // In front by more than the dz: drawn as it is.
        assert_eq!(edge_pixel(mode, 0, BASE_Z - 100)[1], 255, "mode {mode}");
    }
    // In front by one unit, inside the dz: still blended.
    assert!(blended(edge_pixel(0, 8, BASE_Z - 1)));
}

/// The depth stored at (`x`, `y`) by an anti-aliased triangle with the edges of
/// `rect_triangle(1, 14)`, its left one moved half a pixel right and its top at the quarter row
/// `top`, and the depth `z` (s15.16) stepping by `dzdx` and `dzdy`.
fn stored_depth(top: u64, [z, dzdx, dzdy]: [u64; 3], (x, y): (usize, usize)) -> u32 {
    let (mut rdp, mut rdram) = setup();
    // Anti-aliasing and Z update.
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 3);
    list.push(0x3E << 56 | 0x6000);
    let mut edge = rect_triangle(1, 14);
    edge[0] = edge[0] & !0x3FFF | top | 0x09 << 56;
    edge[2] += 0x8000 << 32;
    list.extend(edge);
    list.extend([z << 32 | dzdx, dzdy]);
    run(&mut rdp, &mut rdram, &list);
    let at = 0x6000 + (y * 16 + x) * 2;
    let word = u16::from_be_bytes([rdram[at], rdram[at + 1]]);
    super::pipeline::z_decompress(word >> 2)
}

// angrylion-rdp-plus `z_correct` (nr-wwqf). Stored depths are 15.3.

#[test]
fn a_partly_covered_pixels_depth_is_taken_at_its_first_covered_sample_across() {
    // The left edge at 1.5: pixel 1's first sample is half way across it, where the depth is the
    // one the triangle starts with at its edge.
    let depth = [BASE_Z << 16, 64 << 16, 0];
    assert_eq!(stored_depth(8, depth, (1, 3)), (BASE_Z as u32) << 3);
    // A fully covered pixel keeps the depth at its left side.
    assert_eq!(stored_depth(8, depth, (2, 3)), (BASE_Z as u32 + 32) << 3);
}

#[test]
fn a_partly_covered_pixels_depth_is_taken_at_its_first_covered_sample_down() {
    // The top at row 2.5: the first sample of row 2's pixels is half way down them.
    let depth = [BASE_Z << 16, 0, 64 << 16];
    assert_eq!(stored_depth(10, depth, (3, 2)), (BASE_Z as u32 + 32) << 3);
}

#[test]
fn a_depth_out_of_range_saturates_by_its_top_two_bits() {
    // Past the largest depth it stays the largest, and only below zero is it zero.
    assert_eq!(stored_depth(8, [0xA000_0000, 0, 0], (2, 3)), 0x3FFFF);
    assert_eq!(stored_depth(8, [0xE000_0000, 0, 0], (2, 3)), 0);
}

/// The red of (`x`, `y`) drawn by the triangle of `stored_depth` with its shade, whose red starts
/// at `r` (s15.16) and steps by `drdx` and `drdy`.
fn shaded_red(top: u64, [r, drdx, drdy]: [i32; 3], (x, y): (usize, usize)) -> u8 {
    let (mut rdp, mut rdram) = setup();
    // Anti-aliasing; the combiner passes the shade colour on.
    let mut list = colors(0, combine1(15, 15, 0, 4), 1 << 3 | NO_RGB_DITHER);
    let mut edge = rect_triangle(1, 14);
    edge[0] = edge[0] & !0x3FFF | top | 0x0C << 56;
    edge[2] += 0x8000 << 32;
    list.extend(edge);
    // The red channel is the top 16 bits of each word: integer words, then fraction words.
    let word = |v: i32, shift: u32| u64::from(v as u32 >> shift & 0xFFFF) << 48;
    for shift in [16, 0] {
        list.extend([word(r, shift), word(drdx, shift)]);
    }
    for shift in [16, 0] {
        list.extend([0, word(drdy, shift)]);
    }
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, x, y)[0]
}

// angrylion-rdp-plus `rgba_correct` (nr-74zz).

#[test]
fn a_partly_covered_pixels_shade_is_taken_at_its_first_covered_sample_across() {
    // The left edge at 1.5: pixel 1's first sample is half way across it, where the colour is the
    // one the triangle starts with at its edge.
    let red = [100 << 16, 64 << 16, 0];
    assert_eq!(shaded_red(8, red, (1, 3)), 100);
    // A fully covered pixel keeps the colour at its left side.
    assert_eq!(shaded_red(8, red, (2, 3)), 132);
}

#[test]
fn a_partly_covered_pixels_shade_is_taken_at_its_first_covered_sample_down() {
    // The top at row 2.5: the first sample of row 2's pixels is half way down them.
    assert_eq!(shaded_red(10, [100 << 16, 0, 64 << 16], (3, 2)), 132);
}

#[test]
fn a_shade_out_of_range_clamps_by_its_ninth_bit() {
    // Above 255 it saturates up to 383 and is zero from there, as the low nine bits say; below
    // zero it is therefore zero only down to -128.
    for (red, want) in [(300, 255), (400, 0), (-1, 0), (-200, 255)] {
        assert_eq!(shaded_red(8, [red << 16, 0, 0], (2, 3)), want, "{red}");
    }
}

// ---- the blender's dz shifts on the memory alpha weights (nr-ybzm) ----

/// Red over black with M = memory and B = memory alpha, force blended: the weights are the
/// pixel's 255 >> 3 = 31 and the memory's 7 << 5 >> 3 = 28, each shifted by how far the pixel's
/// dz code and the stored one differ (angrylion-rdp-plus `z_compare`), then the pixel's cut to
/// its top four bits and the memory's low two set. Returns the red of an interior pixel, which is
/// `(255 * a1) >> 5`.
fn memory_weighted_red(stored: u32, pixel: u32) -> u8 {
    let (mut rdp, mut rdram) = setup();
    // Set Primitive Depth with Z update: the buffer's dz.
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | BASE_Z << 16 | 1 << stored);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    rdram[FB as usize..FB as usize + 16 * 16 * 4].fill(0);
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px[3] = 7 << 5;
    }
    let modes = 1 << 14 | 1 << 6 | 1 << 4 | 1 << 2 | 1 << 22 | 1 << 18 | NO_RGB_DITHER;
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x2E << 56 | (BASE_Z - 0x1000) << 16 | 1 << pixel);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 3, 2)[0]
}

#[test]
fn equal_dz_codes_leave_the_memory_alpha_weights_alone() {
    // a1 = 31 & 0x3C = 28.
    assert_eq!(memory_weighted_red(3, 3), 223);
}

#[test]
fn a_pixel_dz_above_the_stored_one_shrinks_the_pixels_weight() {
    // Two codes apart: a1 = (31 >> 2) & 0x3C = 4.
    assert_eq!(memory_weighted_red(1, 3), 31);
    // Never more than four places: a1 = (31 >> 4) & 0x3C = 0.
    assert_eq!(memory_weighted_red(0, 9), 0);
}

/// As above, the blue of the memory pixel showing the memory's weight.
fn memory_weighted_blue(stored: u32, pixel: u32, z_compare: bool) -> u8 {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    list.push(0x2E << 56 | BASE_Z << 16 | 1 << stored);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 200, 7 << 5]);
    }
    let modes =
        1 << 14 | 1 << 6 | u64::from(z_compare) << 4 | 1 << 2 | 1 << 22 | 1 << 18 | NO_RGB_DITHER;
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x2E << 56 | (BASE_Z - 0x1000) << 16 | 1 << pixel);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    pixel32(&rdram, 3, 2)[2]
}

#[test]
fn a_stored_dz_above_the_pixels_shrinks_the_memorys_weight() {
    // a2 = 28 | 3 = 31, so 32 parts of blue: (200 * 32) >> 5.
    assert_eq!(memory_weighted_blue(3, 3, true), 200);
    // Two codes apart: (28 >> 2) | 3 = 7, so 8 parts.
    assert_eq!(memory_weighted_blue(5, 3, true), 50);
    // Four places at most: (28 >> 4) | 3 = 3, so 4 parts.
    assert_eq!(memory_weighted_blue(15, 0, true), 25);
}

#[test]
fn without_z_compare_the_memorys_weight_shifts_by_the_pixels_dz_alone() {
    // Four places up to a dz code of 11, then 15 less the code.
    assert_eq!(memory_weighted_blue(3, 0, false), 25);
    assert_eq!(memory_weighted_blue(3, 11, false), 25);
    // Code 13: (28 >> 2) | 3 = 7.
    assert_eq!(memory_weighted_blue(3, 13, false), 50);
    assert_eq!(memory_weighted_blue(3, 15, false), 200);
}

/// 2-cycle, force blend: the first cycle weighs the combiner against black memory by memory
/// alpha, the second passes it on. The pixel's dz code is 3; the Z buffer holds code 3 up to
/// column 4 and code 1 from column 5 on. The first cycle shifts by the code stored under the pixel
/// processed before (angrylion-rdp-plus `pastrawdzmem`).
#[test]
fn the_first_blender_cycle_of_2_cycle_mode_shifts_by_the_previous_pixels_stored_dz() {
    let (mut rdp, mut rdram) = setup();
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    for (left, right, code) in [(1, 5, 3), (5, 14, 1)] {
        list.push(0x2E << 56 | BASE_Z << 16 | 1 << code);
        list.extend(rect_triangle(left, right));
    }
    run(&mut rdp, &mut rdram, &list);
    for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
        px.copy_from_slice(&[0, 0, 0, 7 << 5]);
    }
    let modes = 1 << 52 | 1 << 14 | 1 << 6 | 1 << 4 | 1 << 2 | 1 << 22 | 1 << 18 | NO_RGB_DITHER;
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x2E << 56 | (BASE_Z - 0x1000) << 16 | 1 << 3);
    list.extend(rect_triangle(1, 14));
    run(&mut rdp, &mut rdram, &list);
    let red = [4, 5, 6].map(|x| pixel32(&rdram, x, 2)[0]);
    // Column 5 still sees column 4's equal code; column 6 sees column 5's smaller one.
    assert_eq!(red, [223, 223, 31]);
}

/// The red of columns 1 and 2 of a 2-cycle memory-alpha primitive with pixel dz code 3, over black
/// memory and a stored code of 3, drawn after a Z-compared primitive whose last pixel had a stored
/// code of 1.
fn first_pixels_after_a_stored_code_of_1(z_compare: bool) -> [u8; 2] {
    let (mut rdp, mut rdram) = setup();
    let black = |rdram: &mut [u8]| {
        for px in rdram[FB as usize..FB as usize + 16 * 16 * 4].chunks_mut(4) {
            px.copy_from_slice(&[0, 0, 0, 7 << 5]);
        }
    };
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3), 1 << 5 | 1 << 2);
    list.push(0x3E << 56 | 0x6000);
    for (left, right, code) in [(1, 8, 3), (8, 15, 1)] {
        list.push(0x2E << 56 | BASE_Z << 16 | 1 << code);
        list.extend(rect_triangle(left, right));
    }
    run(&mut rdp, &mut rdram, &list);
    black(&mut rdram);
    let mut list = colors(
        0xFF00_00FF,
        combine1(15, 15, 0, 3),
        1 << 6 | 1 << 4 | 1 << 2,
    );
    list.push(0x2E << 56 | (BASE_Z - 0x1000) << 16 | 1 << 3);
    list.extend(rect_triangle(8, 14));
    run(&mut rdp, &mut rdram, &list);
    black(&mut rdram);
    let modes = 1 << 52
        | 1 << 14
        | 1 << 6
        | u64::from(z_compare) << 4
        | 1 << 2
        | 1 << 22
        | 1 << 18
        | NO_RGB_DITHER;
    let mut list = colors(0xFF00_00FF, combine1(15, 15, 0, 3) | 3, modes);
    list.push(0x2E << 56 | (BASE_Z - 0x1000) << 16 | 1 << 3);
    list.extend(rect_triangle(1, 6));
    run(&mut rdp, &mut rdram, &list);
    [1, 2].map(|x| pixel32(&rdram, x, 2)[0])
}

#[test]
fn a_primitives_first_pixel_shifts_by_the_stored_dz_the_one_before_it_ended_on() {
    assert_eq!(first_pixels_after_a_stored_code_of_1(true), [31, 223]);
}

#[test]
fn without_z_compare_the_first_blender_cycle_ignores_the_previous_stored_dz() {
    assert_eq!(first_pixels_after_a_stored_code_of_1(false), [223, 223]);
}

#[test]
fn a_save_state_keeps_the_previous_pixels_stored_dz() {
    let (rdp, _) = setup();
    rdp.last_dz.set(5);
    let back: Rdp = serde_json::from_slice(&serde_json::to_vec(&rdp).unwrap()).unwrap();
    assert_eq!(back.last_dz.get(), 5);
}
