use super::*;
use crate::n64::bus::Bus;
use crate::n64::cartridge::Cartridge;
use crate::n64::si::{ControllerState, button};

/// KSEG0, where the test program runs (cached), and KSEG1, where it stores (uncached, so every
/// store lands in RDRAM at once).
const CODE: u64 = 0xFFFF_FFFF_8000_1000;
const DATA: u64 = 0xFFFF_FFFF_A000_2000;

/// A console whose CPU loops for ever: `t0 += 1; *t1 = t0`, with `t1` at [`DATA`].
fn looping() -> N64 {
    let mut rom = vec![0u8; 0x2000];
    rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    let mut n64 = N64::new(Cartridge::from_bytes(&rom).unwrap());
    let program: [u32; 4] = [
        0x2508_0001, // addiu t0, t0, 1
        0xAD28_0000, // sw t0, 0(t1)
        0x0800_0400, // j 0x80001000
        0x0000_0000, // nop
    ];
    for (i, word) in program.iter().enumerate() {
        let at = 0x1000 + i * 4;
        n64.bus.rdram.write32(at, *word);
    }
    n64.cpu.set_gpr(9, DATA);
    n64.cpu.reset_to(CODE);
    // The loop has its line: the tests count one cycle a step.
    n64.cpu.warm_icache(&mut n64.bus);
    n64
}

fn interpreter() -> Runner {
    Candidate::Interpreter.runner()
}

/// The interpreter, but at step `at` (counting from 1) it also adds one to `t0`.
fn wrong_at(at: u64) -> Runner {
    Box::new(move |n64: &mut N64, first: u64, steps: u64| {
        for step in first + 1..=first + steps {
            n64.step();
            if step == at {
                n64.cpu.set_gpr(8, n64.cpu.gpr(8) + 1);
            }
        }
    })
}

#[test]
fn identical_machines_have_no_differences() {
    let mut a = looping();
    let mut b = a.clone();
    assert!(compare(&mut a, &mut b).is_empty());
}

#[test]
fn a_changed_register_is_named_with_both_values() {
    let mut a = looping();
    let mut b = a.clone();
    b.cpu.set_gpr(8, 0x2A);
    assert_eq!(
        compare(&mut a, &mut b),
        vec![Difference {
            path: "cpu.gpr[8]".to_string(),
            reference: "0x0".to_string(),
            candidate: "0x2a".to_string(),
        }]
    );
}

#[test]
fn a_changed_rdram_byte_is_named_by_its_address() {
    let mut a = looping();
    let mut b = a.clone();
    b.bus.rdram.set8(0x12_3456, 7);
    assert_eq!(
        compare(&mut a, &mut b),
        vec![Difference {
            path: "bus.rdram[0x123456]".to_string(),
            reference: "0x0".to_string(),
            candidate: "0x7".to_string(),
        }]
    );
    // The comparison leaves both machines whole.
    assert_eq!(a.bus.rdram.len(), b.bus.rdram.len());
    assert_eq!(b.bus.rdram.get8(0x12_3456), Some(7));
}

#[test]
fn no_more_than_twenty_differences_are_listed() {
    let mut a = looping();
    let mut b = a.clone();
    for i in 0..100 {
        b.bus.rdram.set8(0x4000 + i, 1);
    }
    assert_eq!(compare(&mut a, &mut b).len(), MAX_DIFFERENCES);
}

#[test]
fn the_interpreter_is_identical_to_itself_over_many_intervals() {
    let mut lockstep = Lockstep::new(looping(), interpreter(), Vec::new(), 1000);
    assert_eq!(
        lockstep.run(10_500, |_, _| false),
        Outcome::Identical { steps: 10_500 }
    );
    assert_eq!(lockstep.steps(), 10_500);
    // Both really ran: the loop stored its counter.
    assert_ne!(
        lockstep.reference().bus.rdram.be(0x2000..0x2004),
        [0, 0, 0, 0]
    );
}

fn diverged_at(at: u64, interval: u64) -> Divergence {
    let mut lockstep = Lockstep::new(looping(), wrong_at(at), Vec::new(), interval);
    match lockstep.run(10_000, |_, _| false) {
        Outcome::Diverged(divergence) => divergence,
        other => panic!("expected a divergence at step {at}, got {other:?}"),
    }
}

#[test]
fn a_candidate_that_goes_wrong_is_caught_at_the_step_it_went_wrong() {
    for (at, interval) in [
        (1, 1000),
        (17, 1000),
        (999, 1000),
        (1000, 1000),
        (1001, 1000),
    ] {
        assert_eq!(diverged_at(at, interval).step, at, "interval {interval}");
    }
    assert_eq!(diverged_at(7_777, 1000).step, 7_777);
    assert_eq!(diverged_at(5, 1).step, 5);
}

#[test]
fn the_divergence_names_the_instruction_that_ran_and_what_differs() {
    // Step 1 is the addiu at CODE; the loop is four instructions long.
    let divergence = diverged_at(1, 1000);
    assert_eq!(divergence.pc, CODE);
    assert_eq!(divergence.cycles, 1);
    assert_eq!(
        divergence.differences,
        vec![Difference {
            path: "cpu.gpr[8]".to_string(),
            reference: "0x1".to_string(),
            candidate: "0x2".to_string(),
        }]
    );
    assert_eq!(diverged_at(6, 1000).pc, CODE + 4);
}

#[test]
fn a_run_continues_where_the_last_one_stopped() {
    let mut lockstep = Lockstep::new(looping(), wrong_at(2_500), Vec::new(), 1000);
    assert_eq!(
        lockstep.run(2_000, |_, _| false),
        Outcome::Identical { steps: 2_000 }
    );
    match lockstep.run(2_000, |_, _| false) {
        Outcome::Diverged(divergence) => assert_eq!(divergence.step, 2_500),
        other => panic!("{other:?}"),
    }
}

#[test]
fn run_stops_at_the_first_checkpoint_the_stop_accepts() {
    let mut lockstep = Lockstep::new(looping(), interpreter(), Vec::new(), 1000);
    let outcome = lockstep.run(1_000_000, |_, reference| reference.cpu.gpr(8) >= 1500);
    assert_eq!(outcome, Outcome::Identical { steps: 6_000 });
}

fn press(buttons: u16, from: u64, to: u64) -> Press {
    Press {
        from,
        to,
        state: ControllerState {
            buttons,
            ..ControllerState::default()
        },
    }
}

#[test]
fn presses_split_the_runs_at_their_edges() {
    let pieces = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = pieces.clone();
    let runner: Runner = Box::new(move |n64: &mut N64, first: u64, steps: u64| {
        seen.borrow_mut().push((first, steps));
        for _ in 0..steps {
            n64.step();
        }
    });
    let presses = vec![press(button::A, 150, 400), press(button::START, 900, 1200)];
    let mut lockstep = Lockstep::new(looping(), runner, presses, 1000);
    assert_eq!(
        lockstep.run(2000, |_, _| false),
        Outcome::Identical { steps: 2000 }
    );
    assert_eq!(
        *pieces.borrow(),
        vec![
            (0, 150),
            (150, 250),
            (400, 500),
            (900, 100),
            (1000, 200),
            (1200, 800)
        ]
    );
}

#[test]
fn both_machines_hold_the_controller_the_presses_give() {
    // The test program never reads the controller, so the two would compare equal whatever they
    // held: read what each side holds instead.
    let a = press(button::A, 0, 500);
    let mut lockstep = Lockstep::new(looping(), interpreter(), vec![a.clone()], 100);
    lockstep.run(300, |_, _| false);
    assert_eq!(lockstep.reference().bus.si.pif.controller(0), Some(a.state));
    assert_eq!(lockstep.candidate().bus.si.pif.controller(0), Some(a.state));
    lockstep.run(300, |_, _| false);
    let released = Some(ControllerState::default());
    assert_eq!(lockstep.reference().bus.si.pif.controller(0), released);
    assert_eq!(lockstep.candidate().bus.si.pif.controller(0), released);
}

#[test]
fn each_checkpoint_drains_the_sound_both_sides_played() {
    // Stepped without a frontend, nothing else takes the samples, and every checkpoint would copy
    // and compare a buffer that grows for the whole run.
    let mut booted = looping();
    booted.bus.ai.push_sample((1, -1));
    let mut lockstep = Lockstep::new(booted, interpreter(), Vec::new(), 1000);
    assert_eq!(
        lockstep.run(1000, |_, _| false),
        Outcome::Identical { steps: 1000 }
    );
    assert!(!lockstep.reference().has_audio());
    assert!(!lockstep.candidate().has_audio());
}

#[test]
fn candidates_are_found_by_name() {
    assert_eq!(
        Candidate::from_name("interpreter"),
        Some(Candidate::Interpreter)
    );
    assert_eq!(Candidate::from_name("jit"), None);
    for candidate in Candidate::ALL {
        assert_eq!(Candidate::from_name(candidate.name()), Some(candidate));
    }
}

#[test]
fn the_batched_candidate_is_found_by_name() {
    assert_eq!(Candidate::from_name("batched"), Some(Candidate::Batched));
}

#[test]
fn the_batched_candidate_runs_frames_and_sound_exactly_as_the_interpreter() {
    // The video interface and the audio interface on, so batches end on frames and on sound
    // inside every interval, and the VI interrupt reaches the CPU.
    let mut booted = looping();
    booted.bus.write32(0x0430_000C, 0b10 << 6 | 0b10 << 4);
    booted.bus.write32(0x0440_0000, 3);
    booted.bus.write32(0x0440_0018, 525);
    booted.bus.write32(0x0440_001C, 3093);
    booted.bus.write32(0x0440_000C, 2);
    booted.bus.write32(0x0450_0010, 1103);
    booted.bus.write32(0x0450_0008, 1);
    booted.bus.write32(0x0450_0000, 0x4000);
    booted.bus.write32(0x0450_0004, 0x2_0000);
    let mut lockstep = Lockstep::new(booted, Candidate::Batched.runner(), Vec::new(), 100_000);
    assert_eq!(
        lockstep.run(5_000_000, |_, _| false),
        Outcome::Identical { steps: 5_000_000 }
    );
    assert!(
        lockstep.candidate().bus.vi.frames() >= 2,
        "frames ended inside the run"
    );
}

#[test]
fn the_batched_candidate_follows_an_interrupt_the_cpu_raises_through_the_rsp_registers() {
    // SP_STATUS's set and clear interrupt, with MI's SP interrupt unmasked: MI's line, and the
    // CPU's, rise and fall on stores no timed device sees.
    let mut rom = vec![0u8; 0x2000];
    rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    let mut booted = N64::new(Cartridge::from_bytes(&rom).unwrap());
    let program: [u32; 8] = [
        0x3C0A_A404, // lui t2, 0xA404
        0x340B_0010, // ori t3, zero, 0x10 (set interrupt)
        0xAD4B_0010, // sw t3, 0x10(t2): SP_STATUS
        0x340B_0008, // ori t3, zero, 0x08 (clear interrupt)
        0x2508_0001, // addiu t0, t0, 1
        0xAD4B_0010, // sw t3, 0x10(t2): SP_STATUS
        0x0800_0400, // j 0x80001000
        0x0000_0000, // nop
    ];
    for (i, word) in program.iter().enumerate() {
        let at = 0x1000 + i * 4;
        booted.bus.rdram.write32(at, *word);
    }
    booted.bus.write32(0x0430_000C, 0b10); // MI_MASK: SP on
    booted.cpu.reset_to(CODE);
    // A prime interval, so the checkpoints fall on every phase of the eight-instruction loop,
    // with the line up as well as down.
    let mut lockstep = Lockstep::new(booted, Candidate::Batched.runner(), Vec::new(), 997);
    assert_eq!(
        lockstep.run(20_000, |_, _| false),
        Outcome::Identical { steps: 20_000 }
    );
    assert!(lockstep.candidate().cpu.gpr(8) > 1000, "the loop ran");
}

#[test]
fn every_checkpoint_shows_the_reference() {
    let mut lockstep = Lockstep::new(looping(), interpreter(), Vec::new(), 1000);
    let mut seen = Vec::new();
    lockstep.run(2500, |steps, reference| {
        seen.push((steps, reference.cpu.cycles()));
        false
    });
    assert_eq!(
        seen.iter().map(|s| s.0).collect::<Vec<_>>(),
        [1000, 2000, 2500]
    );
    assert!(
        seen.is_sorted_by(|a, b| a.1 < b.1),
        "the machine has run on"
    );
}

#[test]
fn the_hash_is_the_same_for_the_same_machine() {
    let mut a = looping();
    let mut b = a.clone();
    assert_eq!(machine_hash(&a), machine_hash(&b));
    // Hashing leaves the machine whole.
    assert!(compare(&mut a, &mut b).is_empty());
}

#[test]
fn the_hash_follows_every_register_and_rdram_byte() {
    let a = looping();
    let hash = machine_hash(&a);
    let mut b = a.clone();
    b.cpu.set_gpr(8, 0x2A);
    assert_ne!(machine_hash(&b), hash);
    let mut c = a.clone();
    c.bus.rdram.set8(0x12_3456, 7);
    assert_ne!(machine_hash(&c), hash);
}

/// The looping console with the video and audio interfaces on, some steps in, so its timed
/// devices are owed cycles.
fn owing() -> N64 {
    let mut n64 = looping();
    n64.bus.write32(0x0440_0000, 3);
    n64.bus.write32(0x0440_0018, 525);
    n64.bus.write32(0x0440_001C, 3093);
    n64.bus.write32(0x0450_0010, 1103);
    n64.bus.write32(0x0450_0008, 1);
    n64.bus.write32(0x0450_0000, 0x4000);
    n64.bus.write32(0x0450_0004, 0x2_0000);
    for _ in 0..100 {
        n64.step();
    }
    n64
}

#[test]
fn the_hash_does_not_see_when_the_devices_were_advanced() {
    let mut late = owing();
    let mut early = late.clone();
    // Reading VI_CURRENT advances the timed devices; the console is the same for it.
    early.bus.read32(0x0440_0010);
    let before = early.clone();
    assert!(
        !compare(&mut late, &mut early).is_empty(),
        "the two are stored differently"
    );
    assert_eq!(machine_hash(&late), machine_hash(&early));
    // Hashing leaves the machine as it was.
    assert!(compare(&mut early, &mut before.clone()).is_empty());
}

#[test]
fn the_hash_sees_a_machine_whose_devices_ran_a_cycle_longer() {
    let a = owing();
    let mut b = a.clone();
    b.bus.tick(1);
    assert_ne!(machine_hash(&a), machine_hash(&b));
}
