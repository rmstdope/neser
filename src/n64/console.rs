//! The Nintendo 64 as a console of the platform layer: the core ([`N64`]) behind the
//! hardware-agnostic [`Emulator`] interface the frontends program against.
//!
//! The wrapper owns what a frontend needs and the core does not: the picture on a 4:3 screen, the
//! audio at the host's rate, the controller the player holds, and the notice F8 shows. Only the
//! first controller port is plugged in.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use crate::n64::boot::simulate_boot;
use crate::n64::cartridge::Cartridge;
use crate::n64::save_state::N64SaveState;
use crate::n64::si::{ControllerState, button};
use crate::n64::system::N64;
use crate::n64::vi::Frame;
use crate::platform::app_context::{IntoSharedAppContext, SharedAppContext};
use crate::platform::emulator::{Emulator, SystemType};

/// The picture's normal size: what a game shows on a standard television. A high-resolution
/// picture is shown at [`HIRES_WIDTH`] x [`HIRES_HEIGHT`], the same 4:3 screen, so the window does
/// not change size under the player either way.
pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 240;

/// The screen a high-resolution picture is shown on, every pixel it drew (nr-w1pc): the same 4:3
/// screen as [`SCREEN_WIDTH`] x [`SCREEN_HEIGHT`], with twice the detail.
pub const HIRES_WIDTH: u32 = 640;
pub const HIRES_HEIGHT: u32 = 480;

/// How far the analog stick moves the controller's axes at full deflection: the range a real
/// stick reaches in practice (the byte allows -128..=127).
pub const STICK_RANGE: i8 = 80;

/// How many CPU cycles (93.75 MHz) a frame may take before the picture is shown regardless: two
/// frames' worth at 60 Hz, for as long as the video interface draws none.
/// The most host-rate samples waiting for the audio device; without one (audio off, a headless
/// run) nothing drains the queue, so the oldest are dropped, as the GBA's are.
const MAX_PENDING_SAMPLES: usize = 16_384;
const MAX_CYCLES_PER_FRAME: u64 = 93_750_000 / 30;

/// The ids of the controller's buttons for [`Emulator::set_button`].
pub mod button_id {
    pub const A: u8 = 0;
    pub const B: u8 = 1;
    pub const Z: u8 = 2;
    pub const START: u8 = 3;
    pub const D_UP: u8 = 4;
    pub const D_DOWN: u8 = 5;
    pub const D_LEFT: u8 = 6;
    pub const D_RIGHT: u8 = 7;
    pub const L: u8 = 8;
    pub const R: u8 = 9;
    pub const C_UP: u8 = 10;
    pub const C_DOWN: u8 = 11;
    pub const C_LEFT: u8 = 12;
    pub const C_RIGHT: u8 = 13;
    /// The analog stick pushed all the way in a direction: what a keyboard key does.
    pub const STICK_UP: u8 = 14;
    pub const STICK_DOWN: u8 = 15;
    pub const STICK_LEFT: u8 = 16;
    pub const STICK_RIGHT: u8 = 17;
}

/// The controller bit each button id sets.
fn bit_of(id: u8) -> Option<u16> {
    Some(match id {
        button_id::A => button::A,
        button_id::B => button::B,
        button_id::Z => button::Z,
        button_id::START => button::START,
        button_id::D_UP => button::UP,
        button_id::D_DOWN => button::DOWN,
        button_id::D_LEFT => button::LEFT,
        button_id::D_RIGHT => button::RIGHT,
        button_id::L => button::L,
        button_id::R => button::R,
        button_id::C_UP => button::C_UP,
        button_id::C_DOWN => button::C_DOWN,
        button_id::C_LEFT => button::C_LEFT,
        button_id::C_RIGHT => button::C_RIGHT,
        _ => return None,
    })
}

/// What one [`N64Console::run_batch`] ran.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub steps: u64,
    pub cycles: u64,
}

/// The Nintendo 64 behind the platform's console interface.
// Only the tests fork a console; a clone shares its app context.
#[cfg_attr(test, derive(Clone))]
pub struct N64Console {
    app_context: SharedAppContext,
    machine: Option<N64>,
    /// The file the cartridge was read from, which names the save state beside it.
    rom_path: Option<PathBuf>,
    pal: bool,
    controller: ControllerState,
    /// The stick keys held (up, down, left, right) and where a gamepad's stick is.
    stick_keys: [bool; 4],
    stick_pad: (f32, f32),
    /// VI frames seen so far, to notice a new one.
    frames_seen: u64,
    frame_ready: bool,
    /// CPU cycles run since the last frame was ready.
    cycles_since_frame: u64,
    /// The picture at [`SCREEN_WIDTH`] x [`SCREEN_HEIGHT`], or at [`HIRES_WIDTH`] x
    /// [`HIRES_HEIGHT`] while the game draws at high resolution, RGB. Its length says which.
    picture: Vec<u8>,
    /// Whether the two halves of a serrated picture are joined into one (nr-w1pc).
    join_halves: bool,
    /// This field's own picture, before it is joined (kept to save allocating it each field).
    field: Vec<u8>,
    /// The previous serrated field's place ([`crate::n64::vi::Vi::serrated_field_place`]) and its
    /// own picture, which the next field of the other place is joined with. Only what is shown:
    /// not in the save state.
    last_field: Option<(usize, Vec<u8>)>,
    host_rate: f32,
    /// Where the next host sample lies between the last frame played and the one after it, in
    /// console frames (0.0..1.0 once that one is known).
    resample_phase: f64,
    /// The last frame played, which the next one is interpolated from.
    last_frame: (f32, f32),
    audio: VecDeque<(f32, f32)>,
}

impl N64Console {
    pub fn new(app_context: impl IntoSharedAppContext) -> Self {
        let app_context = app_context.into_shared();
        let join_halves = app_context.borrow().config().n64.join_halves;
        Self {
            app_context,
            machine: None,
            rom_path: None,
            pal: false,
            controller: ControllerState::default(),
            stick_keys: [false; 4],
            stick_pad: (0.0, 0.0),
            frames_seen: 0,
            frame_ready: false,
            cycles_since_frame: 0,
            picture: vec![0; (SCREEN_WIDTH * SCREEN_HEIGHT * 3) as usize],
            join_halves,
            field: Vec::new(),
            last_field: None,
            host_rate: 48_000.0,
            resample_phase: 0.0,
            last_frame: (0.0, 0.0),
            audio: VecDeque::new(),
        }
    }

    /// The size of the picture shown, read from its length (one of the two screens).
    fn screen_size(&self) -> (u32, u32) {
        screen_size_of(self.picture.len()).unwrap_or((SCREEN_WIDTH, SCREEN_HEIGHT))
    }

    /// The machine, once a cartridge is loaded: the speed benchmark watches its CPU between steps.
    pub(crate) fn machine(&self) -> Option<&N64> {
        self.machine.as_ref()
    }

    /// Starts recording every task the RSP runs (`n64_bench --rsp`); nothing without a cartridge.
    pub fn record_rsp_tasks(&mut self) {
        if let Some(machine) = self.machine.as_mut() {
            machine.bus.rsp.record_tasks();
        }
    }

    /// Stops recording and hands over the RSP tasks that ended.
    pub fn take_rsp_recording(&mut self) -> crate::n64::rsp::tape::Recording {
        self.machine
            .as_mut()
            .map(|machine| machine.bus.rsp.take_recording())
            .unwrap_or_default()
    }

    /// Where this game's save state is kept: beside the ROM, as for the other consoles.
    pub fn state_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension("state"))
    }

    /// The game's own save on its cartridge (its EEPROM, SRAM or Flash), as the game has written it;
    /// `None` with no game, or a cartridge that keeps no save.
    pub fn cartridge_save(&self) -> Option<&[u8]> {
        self.machine.as_ref()?.bus.cartridge_save()
    }

    /// Puts a kept cartridge save back, as the cartridge would have kept it; refused, and nothing
    /// changed, when the game keeps no save or the save is not its size.
    pub fn restore_cartridge_save(&mut self, bytes: &[u8]) -> Result<(), String> {
        let Some(machine) = self.machine.as_mut() else {
            return Err("No ROM loaded".to_string());
        };
        machine.bus.restore_cartridge_save(bytes)
    }

    /// Where the desktop keeps the game's cartridge save: a `.sav` beside the ROM, as for the
    /// other consoles.
    #[cfg(not(target_arch = "wasm32"))]
    fn sav_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|path| path.with_extension("sav"))
    }

    /// Puts the cartridge save kept beside the ROM back, if there is one that fits.
    #[cfg(not(target_arch = "wasm32"))]
    fn load_cartridge_save_from_disk(&mut self) {
        let Some(path) = self.sav_path() else {
            return;
        };
        if self.cartridge_save().is_none() || !path.exists() {
            return;
        }
        let outcome = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| self.restore_cartridge_save(&bytes));
        if let Err(e) = outcome {
            crate::platform::debugging::log_info(format!(
                "Warning: ignoring save file {}: {e}",
                path.display()
            ));
        }
    }

    /// Writes the cartridge save beside the ROM, through a temporary file so a crash mid-write
    /// leaves the old one whole.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_cartridge_save_to_disk(&self) -> Result<(), String> {
        let (Some(save), Some(path)) = (self.cartridge_save(), self.sav_path()) else {
            return Ok(());
        };
        let temp = path.with_extension(format!("sav.tmp.{}", std::process::id()));
        std::fs::write(&temp, save)
            .map_err(|e| format!("failed to write {}: {e}", temp.display()))?;
        // Windows will not rename over an existing file.
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        std::fs::rename(&temp, &path)
            .map_err(|e| format!("failed to rename to {}: {e}", path.display()))
    }

    /// The controller as the game will read it.
    pub fn controller(&self) -> ControllerState {
        self.controller
    }

    /// Moves the analog stick with a gamepad: each axis -1.0..=1.0, up and right positive, so
    /// it moves by any amount. A stick key held overrides its axis (the keyboard moves the stick
    /// all the way).
    pub fn set_stick(&mut self, x: f32, y: f32) {
        self.stick_pad = (x, y);
        self.update_stick();
    }

    /// Puts the whole controller in `state`, for a scripted headless run.
    pub(crate) fn set_controller_state(&mut self, state: ControllerState) {
        self.controller = state;
        self.plug_in();
    }

    /// Fields the video interface has drawn.
    pub(crate) fn fields(&self) -> u64 {
        self.machine.as_ref().map_or(0, |m| m.bus.vi.frames())
    }

    fn update_stick(&mut self) {
        let scale = |v: f32| (v.clamp(-1.0, 1.0) * f32::from(STICK_RANGE)).round() as i8;
        let [up, down, left, right] = self.stick_keys;
        let axis = |negative: bool, positive: bool, pad: f32| match (negative, positive) {
            (true, false) => -1.0,
            (false, true) => 1.0,
            _ => pad,
        };
        self.controller.x = scale(axis(left, right, self.stick_pad.0));
        self.controller.y = scale(axis(down, up, self.stick_pad.1));
        self.plug_in();
    }

    fn plug_in(&mut self) {
        if let Some(machine) = self.machine.as_mut() {
            machine.set_controller(0, Some(self.controller));
        }
    }

    /// Runs up to `steps` instructions in one go, stopping early where a frontend has something
    /// to look at: a frame is ready (the video interface ended one, or, while it draws none, the
    /// blank-screen fallback is due) or sound was played. The frame and the sound are then taken
    /// once for the whole batch, exactly as a step at a time would have taken them (nr-99pa.6).
    /// A console with no game runs nothing.
    pub fn run_batch(&mut self, steps: u64) -> Batch {
        self.run_batch_until(steps, u64::MAX)
    }

    /// [`Self::run_batch`] that also stops before any step that would start at or past CPU cycle
    /// `until_cycle`, for [`Emulator::run_cycles`].
    fn run_batch_until(&mut self, steps: u64, until_cycle: u64) -> Batch {
        let Some(machine) = self.machine.as_mut() else {
            return Batch::default();
        };
        let before = machine.cpu.cycles();
        // At least one cycle, so a batch always makes progress, as a single step always did.
        let fallback_at = before
            + MAX_CYCLES_PER_FRAME
                .saturating_sub(self.cycles_since_frame)
                .max(1);
        let ran_steps = machine.run(steps, fallback_at.min(until_cycle));
        let ran = machine.cpu.cycles() - before;
        let frames = machine.bus.vi.frames();
        self.cycles_since_frame += ran;
        if frames != self.frames_seen {
            self.frames_seen = frames;
            self.frame_ready = true;
            self.cycles_since_frame = 0;
            self.capture_picture();
        } else if self.cycles_since_frame >= MAX_CYCLES_PER_FRAME {
            // The video interface is off (a game still starting up) and draws no frames: show
            // what it shows, a black screen, so the window stays alive and the game's input is
            // read.
            self.frame_ready = true;
            self.cycles_since_frame = 0;
            self.capture_picture();
        }
        self.queue_audio();
        Batch {
            steps: ran_steps,
            cycles: ran,
        }
    }

    fn capture_picture(&mut self) {
        let Some(machine) = self.machine.as_ref() else {
            self.show_black();
            return;
        };
        let Some(frame) = machine.frame() else {
            self.show_black();
            return;
        };
        let vi = &machine.bus.vi;
        // The VI's raster is 640 columns whatever the game drew: a 320-pixel line fills it at two
        // columns a pixel, the odd ones blended by the VI's resample.
        let columns = frame.width * vi.columns_drawn() / 640;
        let (field_row, place) = (vi.serrated_field_row(), vi.serrated_field_place());
        self.show_field(&frame, field_row, place, columns);
    }

    /// Whether the two halves of a serrated picture are joined into one steady picture (the
    /// default), or each is shown alone as it comes. Takes effect from the next field.
    pub fn set_join_halves(&mut self, on: bool) {
        self.join_halves = on;
    }

    /// Whether the two halves of a serrated picture are joined ([`Self::set_join_halves`]).
    pub fn join_halves(&self) -> bool {
        self.join_halves
    }

    /// Shows the VI's `frame` ([`scale_to_screen`]). A serrated field (`place` is the row of each
    /// pair it belongs on) is joined with the field before it when that one has the other place
    /// and the same size, and joining is on; otherwise it is shown alone, its rows doubled.
    fn show_field(
        &mut self,
        frame: &Frame,
        field_row: Option<usize>,
        place: Option<usize>,
        columns: usize,
    ) {
        let Some(place) = place.filter(|_| self.join_halves) else {
            // Nothing is joined: the field is drawn straight into the picture, with no copy.
            scale_to_screen(frame, field_row, columns, &mut self.picture);
            self.last_field = None;
            return;
        };
        let (width, _) = scale_to_screen(frame, field_row, columns, &mut self.field);
        self.picture.clone_from(&self.field);
        if let Some((last_place, last)) = &self.last_field
            && *last_place != place
            && last.len() == self.field.len()
        {
            join_fields(&mut self.picture, place, last, width);
        }
        let mut kept = self.last_field.take().map(|(_, b)| b).unwrap_or_default();
        std::mem::swap(&mut kept, &mut self.field);
        self.last_field = Some((place, kept));
    }

    /// A black picture at the normal size: what shows before a game draws.
    fn show_black(&mut self) {
        self.last_field = None;
        self.picture.clear();
        self.picture
            .resize((SCREEN_WIDTH * SCREEN_HEIGHT * 3) as usize, 0);
    }

    /// The VI's own frame, before the screen is made of it (for tests of what the screen shows).
    #[cfg(test)]
    pub(crate) fn vi_frame_for_test(&self) -> Option<Frame> {
        self.machine.as_ref()?.frame()
    }

    /// Shows `rgb` as the picture, one of the two screens' sizes (for tests of what reaches the
    /// page).
    #[cfg(all(test, feature = "wasm"))]
    pub(crate) fn show_picture_for_test(&mut self, rgb: Vec<u8>) {
        assert!(screen_size_of(rgb.len()).is_some());
        self.picture = rgb;
    }

    /// Queues console frames played at `source_rate`, as the machine would (for tests of what
    /// reaches the page).
    #[cfg(all(test, feature = "wasm"))]
    pub(crate) fn queue_frames_for_test(&mut self, frames: &[(i16, i16)], source_rate: f32) {
        self.resample_into_queue(frames, source_rate);
    }

    fn queue_audio(&mut self) {
        let Some(machine) = self.machine.as_mut() else {
            return;
        };
        // Most instructions play no sample.
        if !machine.has_audio() {
            return;
        }
        let frames = machine.take_audio();
        let source_rate = machine.audio_sample_rate() as f32;
        self.resample_into_queue(&frames, source_rate);
    }

    /// Queues `frames`, played at `source_rate`, as host-rate samples, each on the straight line
    /// between the two frames around its time (so the output trails by one frame). Nothing is
    /// low-pass filtered: a host rate below the console's aliases.
    fn resample_into_queue(&mut self, frames: &[(i16, i16)], source_rate: f32) {
        let step = f64::from(source_rate.max(1.0)) / f64::from(self.host_rate);
        for &(left, right) in frames {
            let next = (f32::from(left) / 32768.0, f32::from(right) / 32768.0);
            let last = std::mem::replace(&mut self.last_frame, next);
            while self.resample_phase < 1.0 {
                let t = self.resample_phase as f32;
                if self.audio.len() >= MAX_PENDING_SAMPLES {
                    self.audio.pop_front();
                }
                self.audio.push_back((
                    last.0 + (next.0 - last.0) * t,
                    last.1 + (next.1 - last.1) * t,
                ));
                self.resample_phase += step;
            }
            self.resample_phase -= 1.0;
        }
    }
}

/// The screen a picture is shown on: 640x480 when it carries more than 320 columns or more than
/// 240 rows (a high-resolution picture, nr-w1pc), else 320x240. Both are 4:3, so the frontends
/// draw either into the same screen.
fn screen_size_for(columns: usize, rows: usize) -> (usize, usize) {
    if columns > SCREEN_WIDTH as usize || rows > SCREEN_HEIGHT as usize {
        (HIRES_WIDTH as usize, HIRES_HEIGHT as usize)
    } else {
        (SCREEN_WIDTH as usize, SCREEN_HEIGHT as usize)
    }
}

/// Joins two fields' pictures of `width` RGB pixels a row: `picture` keeps its rows of `place`
/// (0 or 1 of each pair) and takes the others from `other`, the field before it. The rows are
/// joined on the screen, after [`scale_to_screen`]: for a 480-line raster that is the raster's own
/// rows, but a PAL 576-line picture is scaled first, so its joined rows are not in raster order
/// everywhere (PAL is outside nr-w1pc).
fn join_fields(picture: &mut [u8], place: usize, other: &[u8], width: usize) {
    let row = width * 3;
    for (y, (line, from)) in picture.chunks_mut(row).zip(other.chunks(row)).enumerate() {
        if y % 2 != place {
            line.copy_from_slice(from);
        }
    }
}

/// The screen size a picture of `len` RGB bytes is shown at, if it is one of the two.
fn screen_size_of(len: usize) -> Option<(u32, u32)> {
    [(SCREEN_WIDTH, SCREEN_HEIGHT), (HIRES_WIDTH, HIRES_HEIGHT)]
        .into_iter()
        .find(|&(w, h)| (w * h * 3) as usize == len)
}

/// `frame` on its screen ([`screen_size_for`]), nearest pixel, as RGB in `out`, which is resized to
/// fit; returns the screen's size. `columns` is how many distinct columns the picture carries
/// across the frame's width (`frame.width`, or half of it when each pixel spans two columns, as a
/// 320-pixel line does on the VI's 640-column raster): each is taken from the first column it
/// spans, so nothing is blended, and a high-resolution picture keeps every column. A serrated
/// picture lights only the rows of its field (`field_row`, 0 or 1, from
/// [`crate::n64::vi::Vi::serrated_field_row`]) and leaves the others black, so each screen row is
/// taken from the nearest row of that field (nr-s9sw): nearest alone would land on the black rows.
fn scale_to_screen(
    frame: &Frame,
    field_row: Option<usize>,
    columns: usize,
    out: &mut Vec<u8>,
) -> (usize, usize) {
    if frame.width == 0 || frame.height == 0 || columns == 0 {
        let (w, h) = (SCREEN_WIDTH as usize, SCREEN_HEIGHT as usize);
        out.clear();
        out.resize(w * h * 3, 0);
        return (w, h);
    }
    let (w, h) = screen_size_for(columns, frame.height);
    out.resize(w * h * 3, 0);
    for y in 0..h {
        let mut sy = y * frame.height / h;
        if let Some(field) = field_row {
            sy = ((sy & !1) | field).min(frame.height - 1);
        }
        for x in 0..w {
            let sx = x * columns / w * frame.width / columns;
            let src = (sy * frame.width + sx) * 4;
            let dst = (y * w + x) * 3;
            out[dst..dst + 3].copy_from_slice(&frame.rgba[src..src + 3]);
        }
    }
    (w, h)
}

impl Emulator for N64Console {
    fn system_type(&self) -> SystemType {
        SystemType::N64
    }

    fn allowed_shaders(&self) -> &'static [&'static str] {
        crate::filter_names!(crate::platform::shaders::N64)
    }

    fn load_rom(&mut self, bytes: &[u8], name: &str) -> Result<(), String> {
        let cartridge = Cartridge::from_bytes(bytes).map_err(|e| e.player_message())?;
        self.pal = cartridge.is_pal();
        let mut machine = N64::new(cartridge);
        simulate_boot(&mut machine);
        machine.set_controller(0, Some(self.controller));
        self.machine = Some(machine);
        self.rom_path = Some(PathBuf::from(name));
        #[cfg(not(target_arch = "wasm32"))]
        self.load_cartridge_save_from_disk();
        self.frames_seen = 0;
        self.last_field = None;
        self.frame_ready = false;
        self.audio.clear();
        self.cycles_since_frame = 0;
        self.resample_phase = 0.0;
        self.last_frame = (0.0, 0.0);
        self.show_black();
        Ok(())
    }

    /// One instruction: a batch of one step (see [`N64Console::run_batch`]).
    fn run_tick(&mut self) -> u8 {
        if self.machine.is_none() {
            return 0;
        }
        self.run_batch(1).cycles.clamp(1, 255) as u8
    }

    /// Runs batches until a frame is ready (or, with no game, not at all), ending the last one at
    /// the cycle where `cycles` have run, as stepping would end there: a step takes at least one
    /// cycle, and a batch stops before a step that would start past it. The sound played on the
    /// way is left queued for the caller.
    fn run_cycles(&mut self, cycles: u64) -> u64 {
        let Some(start) = self.machine.as_ref().map(|machine| machine.cpu.cycles()) else {
            return 0;
        };
        let until = start.saturating_add(cycles);
        let mut ran = 0;
        while ran < cycles && !self.frame_ready {
            let batch = self.run_batch_until(u64::MAX, until);
            if batch.steps == 0 {
                break;
            }
            ran += batch.cycles;
        }
        ran
    }

    fn is_ready_to_render(&self) -> bool {
        self.frame_ready
    }

    fn clear_ready_to_render(&mut self) {
        self.frame_ready = false;
    }

    /// The size of the picture shown: 640x480 while the game draws at high resolution.
    fn screen_width(&self) -> u32 {
        self.screen_size().0
    }

    fn screen_height(&self) -> u32 {
        self.screen_size().1
    }

    fn screen_snapshot(&self) -> Vec<u8> {
        self.picture.clone()
    }

    fn screen_crc32(&self) -> u32 {
        crate::platform::crc32::crc32(&[&self.picture])
    }

    fn sample_ready(&self) -> bool {
        !self.audio.is_empty()
    }

    fn get_sample(&mut self) -> Option<f32> {
        self.audio.pop_front().map(|(l, r)| (l + r) / 2.0)
    }

    fn get_stereo_sample(&mut self) -> Option<(f32, f32)> {
        self.audio.pop_front()
    }

    fn set_audio_sample_rate(&mut self, rate: f32) {
        self.host_rate = rate;
    }

    fn set_button(&mut self, port: u8, button_id: u8, pressed: bool) {
        // One controller: the first port.
        if port > 1 {
            return;
        }
        if let button_id::STICK_UP..=button_id::STICK_RIGHT = button_id {
            self.stick_keys[usize::from(button_id - button_id::STICK_UP)] = pressed;
            self.update_stick();
            return;
        }
        let Some(bit) = bit_of(button_id) else {
            return;
        };
        if pressed {
            self.controller.buttons |= bit;
        } else {
            self.controller.buttons &= !bit;
        }
        self.plug_in();
    }

    /// The frontends' "release everything" (`0`), as when the last gamepad is unplugged; the
    /// controller has more buttons than a byte, so no other state means anything here.
    fn set_joypad_button_states(&mut self, _port: u8, state: u8) {
        if state == 0 {
            self.controller.buttons = 0;
            self.stick_keys = [false; 4];
            self.stick_pad = (0.0, 0.0);
            self.update_stick();
        }
    }

    fn get_joypad_button_states(&self, _port: u8) -> u8 {
        0
    }

    fn save_state_bytes(&self) -> Result<Vec<u8>, String> {
        let Some(machine) = self.machine.as_ref() else {
            return Err("No ROM loaded".to_string());
        };
        let mut state = N64SaveState::new(machine.bus.cartridge.crc32(), machine);
        state.frames_seen = self.frames_seen;
        state.frame_ready = self.frame_ready;
        state.cycles_since_frame = self.cycles_since_frame;
        state.picture.clone_from(&self.picture);
        state.resample_phase_bits = self.resample_phase.to_bits();
        state.last_frame = self.last_frame;
        state.to_bytes()
    }

    fn load_state_bytes(&mut self, data: &[u8]) -> Result<(), String> {
        let Some(machine) = self.machine.as_mut() else {
            return Err("No ROM loaded".to_string());
        };
        let mut state = N64SaveState::<N64>::from_bytes(data)?;
        if state.rom_crc32 != machine.bus.cartridge.crc32() {
            return Err("the save state is of another game".to_string());
        }
        // A state saved before the core had SRAM carries none: the cartridge keeps what it holds.
        if state.machine.bus.sram.is_empty() {
            state.machine.bus.sram.clone_from(&machine.bus.sram);
        }
        // Nor does one saved before the core had Flash (nr-2ibk).
        if !state.machine.bus.flash.is_present() {
            state.machine.bus.flash.clone_from(&machine.bus.flash);
        }
        // A damaged or edited file must not leave memory the core indexes past.
        if state.machine.bus.rdram.len() != machine.bus.rdram.len()
            || state.machine.bus.sp_mem.len() != machine.bus.sp_mem.len()
            || state.machine.bus.sram.len() != machine.bus.sram.len()
            || state.machine.bus.flash.array.len() != machine.bus.flash.array.len()
            || !state.machine.cpu.caches_are_whole()
            || screen_size_of(state.picture.len()).is_none()
        {
            return Err("the save state is damaged".to_string());
        }
        std::mem::swap(&mut state.machine.bus.cartridge, &mut machine.bus.cartridge);
        *machine = state.machine;
        self.frames_seen = state.frames_seen;
        self.frame_ready = state.frame_ready;
        self.cycles_since_frame = state.cycles_since_frame;
        self.picture = state.picture;
        self.last_field = None;
        self.resample_phase = f64::from_bits(state.resample_phase_bits);
        self.last_frame = state.last_frame;
        // What was waiting to be played belongs to the game as it was before the load, and the
        // controller is in the player's hands, not in the state.
        self.audio.clear();
        self.plug_in();
        Ok(())
    }

    fn reset(&mut self, _soft_reset: bool) {
        // The console boots again from its cartridge, as on a power cycle.
        if let Some(machine) = self.machine.as_mut() {
            let cartridge = machine.bus.cartridge.clone();
            let mut fresh = N64::new(cartridge);
            // The cartridge keeps its save through a reset, as the real one does.
            // The same cartridge has the same EEPROM, SRAM or Flash, so the restore always fits.
            if let Some(save) = machine.bus.cartridge_save() {
                let _ = fresh.bus.restore_cartridge_save(save);
            }
            simulate_boot(&mut fresh);
            fresh.set_controller(0, Some(self.controller));
            *machine = fresh;
        }
        self.frames_seen = 0;
        self.last_field = None;
        self.frame_ready = false;
        self.audio.clear();
        self.cycles_since_frame = 0;
        self.resample_phase = 0.0;
        self.last_frame = (0.0, 0.0);
    }

    fn save_ram(&self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.save_cartridge_save_to_disk();
        #[cfg(target_arch = "wasm32")]
        Ok(())
    }

    fn app_context(&self) -> &SharedAppContext {
        &self.app_context
    }

    fn target_frame_duration(&self) -> Duration {
        if self.pal {
            Duration::from_secs_f64(1.0 / 50.0)
        } else {
            Duration::from_secs_f64(1.001 / 60.0)
        }
    }

    fn f8_action(&mut self) -> Option<String> {
        Some("Palettes aren't available for the N64 yet.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::n64::bus::Bus;
    use crate::platform::app_context::AppContext;

    /// A cartridge image whose boot code loops forever (`j .`), in the z64 byte order.
    fn looping_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[0..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        rom[0x20..0x24].copy_from_slice(b"LOOP");
        // j 0x80000400; nop
        rom[0x1000..0x1004].copy_from_slice(&0x0800_0100u32.to_be_bytes());
        rom
    }

    fn console() -> N64Console {
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&looping_rom(), "loop.z64").unwrap();
        // A spinning program that has its line: the tests count one cycle a step.
        let n64 = c.machine.as_mut().unwrap();
        n64.cpu.warm_icache(&mut n64.bus);
        c
    }

    #[test]
    fn it_is_the_nintendo_64_with_a_fixed_320_by_240_picture() {
        let c = console();
        assert_eq!(c.system_type(), SystemType::N64);
        assert_eq!((c.screen_width(), c.screen_height()), (320, 240));
        assert_eq!(c.screen_snapshot().len(), 320 * 240 * 3);
    }

    #[test]
    fn a_file_that_is_not_an_image_does_not_load() {
        let mut c = N64Console::new(AppContext::new());
        assert!(c.load_rom(&[0; 64], "x.z64").is_err());
    }

    #[test]
    fn running_long_enough_makes_a_frame_ready_until_it_is_cleared() {
        let mut c = console();
        assert!(!c.is_ready_to_render());
        for _ in 0..6_000_000 {
            assert!(c.run_tick() >= 1);
            if c.is_ready_to_render() {
                break;
            }
        }
        assert!(c.is_ready_to_render());
        c.clear_ready_to_render();
        assert!(!c.is_ready_to_render());
    }

    #[test]
    fn a_console_with_no_game_makes_no_progress() {
        let mut c = N64Console::new(AppContext::new());
        assert_eq!(c.run_tick(), 0);
    }

    #[test]
    fn buttons_reach_the_controller_the_game_reads() {
        let mut c = console();
        c.set_button(0, button_id::A, true);
        c.set_button(0, button_id::C_LEFT, true);
        c.set_button(0, button_id::D_UP, true);
        assert_eq!(
            c.controller().buttons,
            button::A | button::C_LEFT | button::UP
        );
        c.set_button(0, button_id::A, false);
        assert_eq!(c.controller().buttons, button::C_LEFT | button::UP);
        c.set_button(0, 99, true);
        assert_eq!(c.controller().buttons, button::C_LEFT | button::UP);
    }

    #[test]
    fn stick_keys_move_the_stick_all_the_way_and_a_pad_by_any_amount() {
        let mut c = console();
        c.set_button(0, button_id::STICK_RIGHT, true);
        c.set_button(0, button_id::STICK_UP, true);
        assert_eq!((c.controller().x, c.controller().y), (80, 80));
        c.set_button(0, button_id::STICK_RIGHT, false);
        c.set_button(0, button_id::STICK_UP, false);
        c.set_stick(0.5, -0.25);
        assert_eq!((c.controller().x, c.controller().y), (40, -20));
        // A held key wins over the pad on its axis.
        c.set_button(0, button_id::STICK_LEFT, true);
        assert_eq!((c.controller().x, c.controller().y), (-80, -20));
    }

    #[test]
    fn opposite_stick_keys_cancel_to_the_pad() {
        let mut c = console();
        c.set_button(0, button_id::STICK_LEFT, true);
        c.set_button(0, button_id::STICK_RIGHT, true);
        assert_eq!(c.controller().x, 0);
    }

    #[test]
    fn releasing_everything_lets_go_of_buttons_and_stick() {
        let mut c = console();
        c.set_button(0, button_id::Z, true);
        c.set_stick(1.0, 1.0);
        c.set_joypad_button_states(0, 0);
        assert_eq!(c.controller(), ControllerState::default());
    }

    #[test]
    fn only_the_first_port_is_a_controller() {
        let mut c = console();
        c.set_button(2, button_id::A, true);
        assert_eq!(c.controller().buttons, 0);
    }

    #[test]
    fn audio_is_resampled_to_the_hosts_rate() {
        let mut c = console();
        c.set_audio_sample_rate(48_000.0);
        let frames: Vec<(i16, i16)> = (0..1000).map(|i| (i, -i)).collect();
        c.resample_into_queue(&frames, 32_000.0);
        let mut out = Vec::new();
        while let Some(sample) = c.get_stereo_sample() {
            out.push(sample);
        }
        // One more or less as the rounding of two thirds falls.
        assert!((1500..=1501).contains(&out.len()), "{}", out.len());
        assert_eq!(out[0], (0.0, 0.0));
        let (l, r) = out[1499];
        // The 1500th sample lies a third of the way from frame 998 to frame 999.
        let end = (998.0 + 1.0 / 3.0) / 32768.0;
        assert!((l - end).abs() < 1e-5 && (r + end).abs() < 1e-5, "{l} {r}");
        // Down to a lower rate makes fewer samples than frames.
        c.set_audio_sample_rate(16_000.0);
        c.resample_into_queue(&frames, 32_000.0);
        assert!((499..=501).contains(&c.audio.len()), "{}", c.audio.len());
        assert!(c.sample_ready());
    }

    /// Game Jam 2024 plays at 32006 Hz and the desktop at 44100 Hz: a tone has to come out as
    /// that tone. Repeating frames to make up the difference misses it by about 0.15 of its 0.5
    /// height at best.
    #[test]
    fn a_tone_keeps_its_shape_at_the_hosts_rate() {
        let (source, host, tone) = (32_006.0_f64, 44_100.0_f64, 3_000.0_f64);
        let wave = |frame: f64| 0.5 * (std::f64::consts::TAU * tone * frame / source).sin();
        let mut c = console();
        c.set_audio_sample_rate(host as f32);
        let frames: Vec<(i16, i16)> = (0..4000)
            .map(|i| {
                let v = (wave(f64::from(i)) * 32768.0) as i16;
                (v, -v)
            })
            .collect();
        // In pieces, as the console hands them over: the joins must not show either.
        for piece in frames.chunks(3) {
            c.resample_into_queue(piece, source as f32);
        }
        let mut worst = 0.0_f64;
        let mut n = 0;
        while let Some((left, right)) = c.get_stereo_sample() {
            // The output trails the input by one source frame.
            let at = f64::from(n) * source / host - 1.0;
            if at >= 0.0 {
                worst = worst.max((f64::from(left) - wave(at)).abs());
                worst = worst.max((f64::from(right) + wave(at)).abs());
            }
            n += 1;
        }
        assert!(n > 5500, "{n} samples");
        assert!(worst < 0.03, "off by {worst} on a tone of height 0.5");
    }

    /// Everything that makes up where the game is, as a save state would hold it.
    fn whereabouts(c: &N64Console) -> (u64, u64, u32) {
        let m = c.machine.as_ref().unwrap();
        let ram = crate::platform::crc32::crc32(&[&m.bus.rdram.to_be_vec()]);
        (m.cpu.cycles(), c.cycles_since_frame, ram)
    }

    fn run(c: &mut N64Console, ticks: usize) {
        for _ in 0..ticks {
            c.run_tick();
        }
    }

    #[test]
    fn a_loaded_state_puts_the_game_back_where_it_was_saved() {
        let mut c = console();
        run(&mut c, 1000);
        c.machine.as_mut().unwrap().bus.rdram.set8(0x1234, 7);
        let saved = whereabouts(&c);
        let state = c.save_state_bytes().unwrap();
        c.machine.as_mut().unwrap().bus.rdram.set8(0x1234, 9);
        run(&mut c, 1000);
        c.load_state_bytes(&state).unwrap();
        assert_eq!(whereabouts(&c), saved);
        assert_eq!(c.save_state_bytes().unwrap(), state);
    }

    #[test]
    fn a_loaded_state_takes_the_controller_as_the_player_holds_it_now() {
        let mut c = console();
        let state = c.save_state_bytes().unwrap();
        c.set_button(0, button_id::A, true);
        c.load_state_bytes(&state).unwrap();
        assert_eq!(c.controller().buttons, button::A);
        let m = c.machine.as_ref().unwrap();
        assert_eq!(m.bus.si.pif.controller(0), Some(c.controller()));
    }

    #[test]
    fn a_state_of_another_game_or_no_state_at_all_is_refused() {
        let mut rom = looping_rom();
        rom[0x20..0x24].copy_from_slice(b"ELSE");
        let mut other = N64Console::new(AppContext::new());
        other.load_rom(&rom, "else.z64").unwrap();
        let state = other.save_state_bytes().unwrap();
        let mut c = console();
        run(&mut c, 100);
        let before = whereabouts(&c);
        assert!(c.load_state_bytes(&state).is_err());
        assert!(c.load_state_bytes(b"not a state").is_err());
        assert_eq!(whereabouts(&c), before);
    }

    #[test]
    fn a_state_whose_memory_is_the_wrong_size_is_refused() {
        let mut c = console();
        let whole = c.save_state_bytes().unwrap();
        c.machine.as_mut().unwrap().bus.rdram = crate::n64::rdram::Rdram::new(16);
        let cut = c.save_state_bytes().unwrap();
        c.load_rom(&looping_rom(), "loop.z64").unwrap();
        assert!(c.load_state_bytes(&cut).is_err());
        assert!(c.load_state_bytes(&whole).is_ok());
    }

    /// A recording keeps the state as its checkpoint and resumes from it.
    #[test]
    fn a_recordings_checkpoint_loads_back() {
        use crate::platform::autorun::{checkpoint_state_for, unpack_state};
        let mut c = console();
        run(&mut c, 100);
        let saved = whereabouts(&c);
        let state = c.save_state_bytes().unwrap();
        let checkpoint = checkpoint_state_for(SystemType::N64, state);
        run(&mut c, 100);
        c.load_state_bytes(&unpack_state(&checkpoint).unwrap())
            .unwrap();
        assert_eq!(whereabouts(&c), saved);
    }

    /// The looping game, declaring a 4 Kbit EEPROM in libdragon's header.
    fn eeprom_console() -> N64Console {
        let mut rom = looping_rom();
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        rom[0x3F] = 0x10;
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&rom, "saves.z64").unwrap();
        c
    }

    #[test]
    fn a_game_without_eeprom_has_no_cartridge_save() {
        let mut c = console();
        assert_eq!(c.cartridge_save(), None);
        assert!(c.restore_cartridge_save(&[0; 512]).is_err());
        assert_eq!(N64Console::new(AppContext::new()).cartridge_save(), None);
    }

    #[test]
    fn a_kept_cartridge_save_is_restored_and_given_back() {
        let mut c = eeprom_console();
        assert_eq!(c.cartridge_save(), Some(&[0xFF; 512][..]));
        let kept: Vec<u8> = (0..512).map(|i| i as u8).collect();
        c.restore_cartridge_save(&kept).unwrap();
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
        assert!(c.restore_cartridge_save(&[0; 2048]).is_err());
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
    }

    #[test]
    fn a_reset_keeps_the_cartridge_save() {
        for soft in [true, false] {
            let mut c = eeprom_console();
            let kept = vec![0x5A; 512];
            c.restore_cartridge_save(&kept).unwrap();
            run(&mut c, 100);
            c.reset(soft);
            assert_eq!(c.cartridge_save(), Some(&kept[..]), "soft reset: {soft}");
        }
    }

    #[test]
    fn a_save_state_carries_the_cartridge_save_of_its_moment() {
        let mut c = eeprom_console();
        c.restore_cartridge_save(&[1; 512]).unwrap();
        let state = c.save_state_bytes().unwrap();
        c.restore_cartridge_save(&[2; 512]).unwrap();
        c.load_state_bytes(&state).unwrap();
        assert_eq!(c.cartridge_save(), Some(&[1; 512][..]));
    }

    /// The looping game, declaring a 256 Kbit SRAM in libdragon's header.
    fn sram_console() -> N64Console {
        let mut rom = looping_rom();
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        rom[0x3F] = 0x30;
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&rom, "sram.z64").unwrap();
        c
    }

    #[test]
    fn an_sram_game_gives_out_and_takes_back_its_save() {
        let mut c = sram_console();
        assert_eq!(c.cartridge_save(), Some(&[0xFF; 0x8000][..]));
        let kept: Vec<u8> = (0..0x8000).map(|i| i as u8).collect();
        c.restore_cartridge_save(&kept).unwrap();
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
        assert!(c.restore_cartridge_save(&[0; 512]).is_err());
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
    }

    #[test]
    fn a_reset_keeps_the_sram() {
        for soft in [true, false] {
            let mut c = sram_console();
            let kept = vec![0x5A; 0x8000];
            c.restore_cartridge_save(&kept).unwrap();
            run(&mut c, 100);
            c.reset(soft);
            assert_eq!(c.cartridge_save(), Some(&kept[..]), "soft reset: {soft}");
        }
    }

    #[test]
    fn a_save_state_carries_the_sram_of_its_moment() {
        let mut c = sram_console();
        c.restore_cartridge_save(&[1; 0x8000]).unwrap();
        let state = c.save_state_bytes().unwrap();
        c.restore_cartridge_save(&[2; 0x8000]).unwrap();
        c.load_state_bytes(&state).unwrap();
        assert_eq!(c.cartridge_save(), Some(&[1; 0x8000][..]));
    }

    #[test]
    fn a_state_from_before_sram_keeps_the_cartridges_sram() {
        // A state saved before the core had SRAM carries none: the cartridge keeps what it holds.
        let mut c = sram_console();
        c.machine.as_mut().unwrap().bus.sram.clear();
        let old = c.save_state_bytes().unwrap();
        let mut c = sram_console();
        c.restore_cartridge_save(&[7; 0x8000]).unwrap();
        c.load_state_bytes(&old).unwrap();
        assert_eq!(c.cartridge_save(), Some(&[7; 0x8000][..]));
    }

    #[test]
    fn a_state_whose_sram_is_the_wrong_size_is_refused() {
        let mut c = sram_console();
        c.machine.as_mut().unwrap().bus.sram.truncate(16);
        let cut = c.save_state_bytes().unwrap();
        let mut c = sram_console();
        c.restore_cartridge_save(&[7; 0x8000]).unwrap();
        assert!(c.load_state_bytes(&cut).is_err());
        assert_eq!(c.cartridge_save(), Some(&[7; 0x8000][..]));
    }

    /// The looping game, declaring a 1 Mbit Flash in libdragon's header.
    fn flash_rom() -> Vec<u8> {
        let mut rom = looping_rom();
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        rom[0x3F] = 0x50;
        rom
    }

    fn flash_console() -> N64Console {
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&flash_rom(), "flash.z64").unwrap();
        c
    }

    const FLASH: usize = 128 * 1024;

    #[test]
    fn a_flash_game_gives_out_and_takes_back_its_save() {
        let mut c = flash_console();
        assert_eq!(c.cartridge_save(), Some(&[0xFF; FLASH][..]));
        let kept: Vec<u8> = (0..FLASH).map(|i| (i % 253) as u8).collect();
        c.restore_cartridge_save(&kept).unwrap();
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
        assert!(c.restore_cartridge_save(&[0; 0x8000]).is_err());
        assert_eq!(c.cartridge_save(), Some(&kept[..]));
    }

    #[test]
    fn a_reset_keeps_the_flash() {
        for soft in [true, false] {
            let mut c = flash_console();
            let kept = vec![0x5A; FLASH];
            c.restore_cartridge_save(&kept).unwrap();
            run(&mut c, 100);
            c.reset(soft);
            assert_eq!(c.cartridge_save(), Some(&kept[..]), "soft reset: {soft}");
        }
    }

    #[test]
    fn a_save_state_carries_the_flash_of_its_moment() {
        let mut c = flash_console();
        c.restore_cartridge_save(&vec![1; FLASH]).unwrap();
        let state = c.save_state_bytes().unwrap();
        c.restore_cartridge_save(&vec![2; FLASH]).unwrap();
        c.load_state_bytes(&state).unwrap();
        assert_eq!(c.cartridge_save(), Some(&vec![1; FLASH][..]));
    }

    #[test]
    fn a_state_from_before_flash_keeps_the_cartridges_flash() {
        // A state saved before the core had Flash carries none: the cartridge keeps what it holds.
        let mut c = flash_console();
        c.machine.as_mut().unwrap().bus.flash = crate::n64::flash::Flash::default();
        let old = c.save_state_bytes().unwrap();
        let mut c = flash_console();
        c.restore_cartridge_save(&vec![7; FLASH]).unwrap();
        c.load_state_bytes(&old).unwrap();
        assert_eq!(c.cartridge_save(), Some(&vec![7; FLASH][..]));
    }

    #[test]
    fn a_state_whose_flash_is_the_wrong_size_is_refused() {
        let mut c = flash_console();
        c.machine.as_mut().unwrap().bus.flash.array.truncate(16);
        let cut = c.save_state_bytes().unwrap();
        let mut c = flash_console();
        c.restore_cartridge_save(&vec![7; FLASH]).unwrap();
        assert!(c.load_state_bytes(&cut).is_err());
        assert_eq!(c.cartridge_save(), Some(&vec![7; FLASH][..]));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_flash_save_is_written_beside_the_rom_and_read_back_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.z64");
        let path = path.to_str().unwrap();
        let kept: Vec<u8> = (0..FLASH).map(|i| (i * 7) as u8).collect();
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&flash_rom(), path).unwrap();
        c.restore_cartridge_save(&kept).unwrap();
        c.save_ram().unwrap();
        assert_eq!(std::fs::read(dir.path().join("game.sav")).unwrap(), kept);
        let mut again = N64Console::new(AppContext::new());
        again.load_rom(&flash_rom(), path).unwrap();
        assert_eq!(again.cartridge_save(), Some(&kept[..]));
    }

    /// The SRAM game, as the desktop opens it from `dir`.
    #[cfg(not(target_arch = "wasm32"))]
    fn sram_game_in(dir: &std::path::Path) -> (Vec<u8>, String) {
        let mut rom = looping_rom();
        rom[0x3C..0x3E].copy_from_slice(b"ED");
        rom[0x3F] = 0x30;
        (rom, dir.join("game.z64").to_str().unwrap().to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_cartridge_save_is_written_beside_the_rom_and_read_back_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let (rom, path) = sram_game_in(dir.path());
        let kept: Vec<u8> = (0..0x8000).map(|i| (i * 7) as u8).collect();
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&rom, &path).unwrap();
        c.restore_cartridge_save(&kept).unwrap();
        c.save_ram().unwrap();
        assert_eq!(std::fs::read(dir.path().join("game.sav")).unwrap(), kept);
        let mut again = N64Console::new(AppContext::new());
        again.load_rom(&rom, &path).unwrap();
        assert_eq!(again.cartridge_save(), Some(&kept[..]));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_sav_of_the_wrong_size_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (rom, path) = sram_game_in(dir.path());
        std::fs::write(dir.path().join("game.sav"), [1u8; 512]).unwrap();
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&rom, &path).unwrap();
        assert_eq!(c.cartridge_save(), Some(&[0xFF; 0x8000][..]));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_game_without_a_cartridge_save_writes_no_sav() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loop.z64");
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&looping_rom(), path.to_str().unwrap()).unwrap();
        c.save_ram().unwrap();
        assert!(!dir.path().join("loop.sav").exists());
        assert!(N64Console::new(AppContext::new()).save_ram().is_ok());
    }

    #[test]
    fn with_no_game_there_is_nothing_to_save_or_load() {
        let mut c = N64Console::new(AppContext::new());
        assert!(c.save_state_bytes().is_err());
        assert!(c.load_state_bytes(b"{}").is_err());
        assert_eq!(c.state_path(), None);
    }

    #[test]
    fn the_state_file_lies_beside_the_rom() {
        let mut c = N64Console::new(AppContext::new());
        c.load_rom(&looping_rom(), "games/loop.z64").unwrap();
        assert_eq!(c.state_path(), Some("games/loop.state".into()));
    }

    #[test]
    fn f8_shows_the_notice() {
        let mut c = console();
        assert_eq!(
            c.f8_action().as_deref(),
            Some("Palettes aren't available for the N64 yet.")
        );
    }

    #[test]
    fn a_pal_cartridge_runs_at_50_hz_and_an_ntsc_one_at_59_94() {
        let ntsc = console();
        assert!((ntsc.target_frame_duration().as_secs_f64() - 1.001 / 60.0).abs() < 1e-9);
        let mut rom = looping_rom();
        rom[0x3E] = b'P';
        let mut pal = N64Console::new(AppContext::new());
        pal.load_rom(&rom, "pal.z64").unwrap();
        assert_eq!(pal.target_frame_duration(), Duration::from_secs_f64(0.02));
    }

    /// A `width` x `height` frame whose every pixel tells where it is.
    fn numbered(width: usize, height: usize) -> Frame {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[x as u8, (x >> 8) as u8, y as u8, 255]);
            }
        }
        Frame {
            width,
            height,
            rgba,
        }
    }

    fn pixel(picture: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
        let at = (y * width + x) * 3;
        [picture[at], picture[at + 1], picture[at + 2]]
    }

    #[test]
    fn a_640_wide_picture_is_shown_with_every_column() {
        let frame = numbered(640, 480);
        let mut out = Vec::new();
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (640, 480)
        );
        assert_eq!(out.len(), 640 * 480 * 3);
        for y in 0..480 {
            for x in 0..640 {
                assert_eq!(pixel(&out, 640, x, y), [x as u8, (x >> 8) as u8, y as u8]);
            }
        }
    }

    #[test]
    fn a_640_by_240_picture_is_shown_on_the_640_by_480_screen() {
        let frame = numbered(640, 240);
        let mut out = Vec::new();
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (640, 480)
        );
        for y in 0..480 {
            for x in 0..640 {
                assert_eq!(
                    pixel(&out, 640, x, y),
                    [x as u8, (x >> 8) as u8, (y / 2) as u8]
                );
            }
        }
    }

    #[test]
    fn a_320_by_480_picture_is_shown_with_every_row() {
        let frame = numbered(320, 480);
        let mut out = Vec::new();
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (640, 480)
        );
        assert_eq!(pixel(&out, 640, 639, 479), [63, 1, (479 % 256) as u8]);
        assert_eq!(pixel(&out, 640, 2, 1), [1, 0, 1]);
    }

    #[test]
    fn a_320_pixel_line_on_the_vis_640_raster_shows_its_own_pixels() {
        let frame = numbered(640, 240);
        let mut out = Vec::new();
        assert_eq!(scale_to_screen(&frame, None, 320, &mut out), (320, 240));
        for y in 0..240 {
            for x in 0..320 {
                let sx = 2 * x;
                assert_eq!(pixel(&out, 320, x, y), [sx as u8, (sx >> 8) as u8, y as u8]);
            }
        }
    }

    #[test]
    fn a_serrated_320_pixel_picture_shows_each_pixel_twice_across() {
        let frame = numbered(640, 480);
        let mut out = Vec::new();
        assert_eq!(scale_to_screen(&frame, Some(1), 320, &mut out), (640, 480));
        for (x, y) in [(0, 0), (1, 0), (2, 5), (3, 5), (639, 479)] {
            let (sx, sy) = (x & !1, y | 1);
            assert_eq!(
                pixel(&out, 640, x, y),
                [sx as u8, (sx >> 8) as u8, sy as u8]
            );
        }
    }

    #[test]
    fn a_normal_picture_keeps_the_320_by_240_screen() {
        let frame = numbered(320, 240);
        let mut out = Vec::new();
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (320, 240)
        );
        assert_eq!(out.len(), 320 * 240 * 3);
        assert_eq!(pixel(&out, 320, 319, 239), [63, 1, 239]);
    }

    #[test]
    fn the_screen_is_the_size_of_the_picture_shown() {
        let mut c = console();
        c.picture = vec![1; 640 * 480 * 3];
        assert_eq!((c.screen_width(), c.screen_height()), (640, 480));
        c.load_rom(&looping_rom(), "loop.z64").unwrap();
        assert_eq!((c.screen_width(), c.screen_height()), (320, 240));
        assert_eq!(c.screen_snapshot().len(), 320 * 240 * 3);
    }

    #[test]
    fn a_save_state_keeps_a_high_resolution_picture() {
        let mut c = console();
        c.picture = vec![5; 640 * 480 * 3];
        let state = c.save_state_bytes().unwrap();
        c.picture = vec![0; 320 * 240 * 3];
        c.load_state_bytes(&state).unwrap();
        assert_eq!((c.screen_width(), c.screen_height()), (640, 480));
        assert_eq!(c.screen_snapshot(), vec![5; 640 * 480 * 3]);
    }

    #[test]
    fn a_save_state_with_a_picture_of_no_screen_size_is_damaged() {
        let mut c = console();
        c.picture = vec![5; 641 * 480 * 3];
        let state = c.save_state_bytes().unwrap();
        c.picture = vec![0; 320 * 240 * 3];
        assert!(c.load_state_bytes(&state).is_err());
    }

    #[test]
    fn a_picture_of_another_size_is_scaled_to_the_screen() {
        let frame = Frame {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 9, 9, 9, 255,
            ],
        };
        let mut out = Vec::new();
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (320, 240)
        );
        assert_eq!(&out[0..3], &[255, 0, 0]);
        assert_eq!(&out[(319) * 3..(319) * 3 + 3], &[0, 255, 0]);
        let last = (239 * 320 + 319) * 3;
        assert_eq!(&out[last..last + 3], &[9, 9, 9]);
    }

    /// A 640x480 serrated picture with only the rows of field row `lit` white.
    fn serrated(lit: usize) -> Frame {
        let mut rgba = vec![0u8; 640 * 480 * 4];
        for (row, line) in rgba.chunks_mut(640 * 4).enumerate() {
            if row % 2 == lit {
                line.fill(255);
            }
        }
        Frame {
            width: 640,
            height: 480,
            rgba,
        }
    }

    #[test]
    fn a_serrated_picture_is_shown_from_the_rows_of_its_field() {
        for lit in [0, 1] {
            let mut out = Vec::new();
            assert_eq!(
                scale_to_screen(&serrated(lit), Some(lit), 640, &mut out),
                (640, 480)
            );
            assert!(out.iter().all(|&b| b == 255), "field row {lit}");
        }
    }

    /// A 640x480 serrated half lighting field row `lit` in grey `value`.
    fn half(lit: usize, value: u8) -> Frame {
        let mut frame = serrated(lit);
        for b in frame.rgba.iter_mut().filter(|b| **b == 255) {
            *b = value;
        }
        frame
    }

    /// The grey of each row of a 640x480 picture, or `None` for a row that is not one grey.
    fn row_greys(picture: &[u8]) -> Vec<Option<u8>> {
        picture
            .chunks(640 * 3)
            .map(|row| row.iter().all(|&b| b == row[0]).then_some(row[0]))
            .collect()
    }

    #[test]
    fn two_serrated_halves_are_joined_each_on_its_own_rows() {
        // CPUADD's case: both halves light the odd rows, and their places differ.
        let mut c = N64Console::new(AppContext::new());
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        c.show_field(&half(1, 100), Some(1), Some(0), 640);
        let joined: Vec<_> = (0..480)
            .map(|y| Some(if y % 2 == 1 { 200 } else { 100 }))
            .collect();
        assert_eq!(row_greys(&c.picture), joined);
        // The next half replaces its own rows only: the picture stays as it was.
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        assert_eq!(row_greys(&c.picture), joined, "steady");
    }

    #[test]
    fn a_half_with_no_partner_is_shown_alone() {
        let mut c = N64Console::new(AppContext::new());
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        assert_eq!(row_greys(&c.picture), vec![Some(200); 480], "first half");
        c.show_field(&half(1, 100), Some(1), Some(1), 640);
        assert_eq!(row_greys(&c.picture), vec![Some(100); 480], "same place");
    }

    #[test]
    fn a_half_from_before_a_resolution_switch_is_not_joined() {
        let mut c = N64Console::new(AppContext::new());
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        c.show_field(&numbered(640, 240), None, None, 320);
        assert_eq!(c.screen_width(), 320);
        c.show_field(&half(1, 100), Some(1), Some(0), 640);
        assert_eq!(row_greys(&c.picture), vec![Some(100); 480]);
    }

    #[test]
    fn with_join_halves_off_each_half_is_shown_alone() {
        let mut c = N64Console::new(AppContext::new());
        c.set_join_halves(false);
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        c.show_field(&half(1, 100), Some(1), Some(0), 640);
        assert_eq!(row_greys(&c.picture), vec![Some(100); 480]);
        // Switched on, halves are joined from the next half that has a partner.
        c.set_join_halves(true);
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        c.show_field(&half(1, 100), Some(1), Some(0), 640);
        assert_eq!(row_greys(&c.picture)[0..2], [Some(100), Some(200)]);
    }

    #[test]
    fn the_settings_file_decides_whether_halves_are_joined() {
        let mut config = crate::platform::config::Config::default();
        config.n64.join_halves = false;
        let mut c = N64Console::new(AppContext::new_with_config(config));
        c.show_field(&half(1, 200), Some(1), Some(1), 640);
        c.show_field(&half(1, 100), Some(1), Some(0), 640);
        assert_eq!(row_greys(&c.picture), vec![Some(100); 480]);
    }

    #[test]
    fn an_empty_picture_shows_black_instead_of_panicking() {
        let frame = Frame {
            width: 320,
            height: 0,
            rgba: vec![],
        };
        let mut out = vec![7u8; 640 * 480 * 3];
        assert_eq!(
            scale_to_screen(&frame, None, frame.width, &mut out),
            (320, 240)
        );
        assert_eq!(out.len(), 320 * 240 * 3);
        assert!(out.iter().all(|&b| b == 0));
    }

    #[test]
    fn audio_nobody_plays_does_not_pile_up_without_end() {
        let mut c = console();
        c.set_audio_sample_rate(48_000.0);
        let burst = vec![(1000i16, -1000i16); 100_000];
        c.resample_into_queue(&burst, 48_000.0);
        assert_eq!(c.audio.len(), MAX_PENDING_SAMPLES);
    }

    /// The looping game with the video interface drawing (its interrupt off, so the loop runs on)
    /// and the audio interface playing.
    fn drawing_and_playing() -> N64Console {
        let mut c = console();
        c.set_audio_sample_rate(48_000.0);
        let bus = &mut c.machine.as_mut().unwrap().bus;
        bus.write32(0x0440_0000, 3);
        bus.write32(0x0440_0018, 525);
        bus.write32(0x0440_001C, 3093);
        bus.write32(0x0450_0010, 1103);
        bus.write32(0x0450_0008, 1);
        bus.write32(0x0450_0000, 0x10_0000);
        bus.write32(0x0450_0004, 0x2_0000);
        c
    }

    /// Runs `c` to its next frame one `run_tick` at a time, as the frontends did before batches,
    /// taking the sound after every tick: (steps, sound).
    fn ticked_to_a_frame(c: &mut N64Console) -> (u64, Vec<(f32, f32)>) {
        let (mut steps, mut sound) = (0, Vec::new());
        while !c.is_ready_to_render() {
            c.run_tick();
            steps += 1;
            while let Some(s) = c.get_stereo_sample() {
                sound.push(s);
            }
        }
        (steps, sound)
    }

    /// Runs `c` to its next frame in batches, taking the sound after every batch.
    fn batched_to_a_frame(c: &mut N64Console) -> (u64, Vec<(f32, f32)>) {
        let (mut steps, mut sound) = (0, Vec::new());
        while !c.is_ready_to_render() {
            steps += c.run_batch(u64::MAX).steps;
            while let Some(s) = c.get_stereo_sample() {
                sound.push(s);
            }
        }
        (steps, sound)
    }

    #[test]
    fn a_batch_ends_with_the_frame_and_sound_a_tick_loop_ends_with() {
        let mut ticked = drawing_and_playing();
        let mut batched = ticked.clone();
        for _ in 0..2 {
            let (steps, sound) = ticked_to_a_frame(&mut ticked);
            assert!(!sound.is_empty(), "the frame played sound");
            assert_eq!(batched_to_a_frame(&mut batched), (steps, sound));
            assert_eq!(batched.screen_crc32(), ticked.screen_crc32());
            assert_eq!(batched.fields(), ticked.fields());
            ticked.clear_ready_to_render();
            batched.clear_ready_to_render();
        }
    }

    #[test]
    fn a_batch_on_a_blank_screen_ends_where_the_fallback_does() {
        let mut ticked = console();
        let mut batched = ticked.clone();
        let (steps, _) = ticked_to_a_frame(&mut ticked);
        assert_eq!(steps, MAX_CYCLES_PER_FRAME);
        assert_eq!(batched.run_batch(u64::MAX).steps, steps);
        assert!(batched.is_ready_to_render());
    }

    #[test]
    fn a_batch_runs_no_more_steps_than_asked() {
        let mut c = console();
        assert_eq!(
            c.run_batch(1000),
            Batch {
                steps: 1000,
                cycles: 1000
            }
        );
        assert!(!c.is_ready_to_render());
    }

    #[test]
    fn a_batch_with_no_game_runs_nothing() {
        let mut c = N64Console::new(AppContext::new());
        assert_eq!(c.run_batch(u64::MAX), Batch::default());
        c.run_until_frame();
        assert!(!c.is_ready_to_render());
    }

    #[test]
    fn run_frame_stops_with_a_frame_ready_and_its_sound_queued() {
        let mut ticked = drawing_and_playing();
        let mut framed = ticked.clone();
        let (_, sound) = ticked_to_a_frame(&mut ticked);
        framed.run_until_frame();
        assert!(framed.is_ready_to_render());
        let mut queued = Vec::new();
        while let Some(s) = framed.get_stereo_sample() {
            queued.push(s);
        }
        assert_eq!(queued, sound);
    }

    #[test]
    fn reset_boots_the_game_again() {
        let mut c = console();
        for _ in 0..1000 {
            c.run_tick();
        }
        c.reset(false);
        assert!(!c.is_ready_to_render());
        assert_eq!(c.machine.as_ref().unwrap().cpu.pc(), 0xFFFF_FFFF_8000_0400);
    }
}
