//! Plum's Genesis / Mega Drive core: the 68000 (`cpu::m68k`), the Z80 (`cpu::z80`, Cherry's),
//! the cartridge (`cart`), the VDP (`vdp`) and the rest of the system (`system`). No
//! dependencies by default; the `savestate` feature adds serde + bincode.

pub mod cart;
pub mod cpu;
pub mod eeprom;
pub mod opn;
pub mod psg;
pub mod system;
pub mod vdp;
pub mod ym2612;

use cart::{Cart, Region};
use cpu::m68k::M68k;
use cpu::z80::Z80;
use system::{HBLANK_AT, LINE_CLOCKS, System, Z80_DIVIDER};

/// A Genesis with a cartridge in.
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Genesis {
    pub cpu: M68k,
    pub z80: Z80,
    pub sys: System,
    /// The Z80's clock in master clocks (it runs behind the 68000 and catches up).
    pub z80_clock: u64,
    /// Frames run since power-on.
    pub frame: u64,
    /// The resampler from the YM2612's rate to [`AUDIO_RATE`] (host state, not saved).
    #[cfg_attr(feature = "savestate", serde(skip))]
    resample: Resampler,
}

/// The rate [`Genesis::drain_audio`] delivers.
pub const AUDIO_RATE: u32 = 44_100;

/// Master clock rates (NTSC, PAL).
pub const MASTER_HZ_NTSC: u64 = 53_693_175;
pub const MASTER_HZ_PAL: u64 = 53_203_424;

/// Linear interpolation from the chip's samples to [`AUDIO_RATE`]: the position between the last
/// sample of the previous batch and the next, in 32.32 fixed point. Then the console's output
/// coupling: a one-pole high-pass at about 5 Hz takes the DC (the Model 1 DAC's offset) out.
#[derive(Clone, Copy)]
struct Resampler {
    /// The output rate (default [`AUDIO_RATE`]).
    rate: u32,
    pos: u64,
    prev: [i16; 2],
    /// The high-pass's last input and output, per side (output in 16.16).
    hp_in: [i32; 2],
    hp_out: [i64; 2],
}

impl Default for Resampler {
    fn default() -> Self {
        Resampler { rate: AUDIO_RATE, pos: 0, prev: [0; 2], hp_in: [0; 2], hp_out: [0; 2] }
    }
}

impl Resampler {
    /// The high-pass: y = x - x' + 0.99929 y' (R = 1 - 2 pi 5 / 44100).
    fn high_pass(&mut self, side: usize, x: i32) -> i16 {
        const R: i64 = 65489; // 0.99929 in 0.16
        let y = ((x - self.hp_in[side]) as i64) * 65536 + ((self.hp_out[side] * R) >> 16);
        self.hp_in[side] = x;
        self.hp_out[side] = y;
        (y >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16
    }
}

#[cfg(feature = "savestate")]
impl Genesis {
    /// The machine's state (bincode). The cart's ROM and backup RAM are not part of it.
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serialize(self).expect("a Genesis always serializes")
    }

    /// Restores a [`Genesis::save_state`] state made with the same cart, keeping the cart's ROM
    /// and its backup RAM (a load never rolls a save back). The picture is blank until the next
    /// frame.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mut new: Genesis = bincode::deserialize(data).map_err(|e| e.to_string())?;
        if new.sys.cart.header != self.sys.cart.header {
            return Err(format!("a state of {:?}, not of this cart", new.sys.cart.header.title()));
        }
        new.sys.cart.rom = std::mem::take(&mut self.sys.cart.rom);
        new.sys.sram = std::mem::take(&mut self.sys.sram);
        new.sys.sram_dirty = self.sys.sram_dirty;
        // the host's audio settings and the sound already resampled stay
        new.resample = self.resample;
        *self = new;
        Ok(())
    }
}

impl Genesis {
    /// The cart's backup RAM, if it has any (its bytes in address order; for an odd- or
    /// even-only RAM, only the bytes it stores).
    pub fn sram(&self) -> Option<&[u8]> {
        (!self.sys.sram.is_empty()).then_some(&self.sys.sram[..])
    }

    /// Whether the cart keeps its backup memory with the power off (header type byte bit 6, or an
    /// EEPROM): worth a file.
    pub fn sram_battery(&self) -> bool {
        self.sys.eeprom.is_some() || self.sys.cart.header.sram.is_some_and(|d| d.kind & 0x40 != 0)
    }

    /// Puts a saved backup RAM image in (a shorter image fills the start, a longer one is cut).
    pub fn load_sram(&mut self, data: &[u8]) {
        let n = data.len().min(self.sys.sram.len());
        self.sys.sram[..n].copy_from_slice(&data[..n]);
        self.sys.sram_dirty = false;
    }

    /// Whether the backup RAM was written since the last call (the frontend's cue to save it).
    pub fn take_sram_dirty(&mut self) -> bool {
        std::mem::take(&mut self.sys.sram_dirty)
    }

    /// Powers on with `cart`, running as `region` (`None`: the region the header prefers).
    pub fn new(cart: Cart, region: Option<Region>) -> Genesis {
        let region = region.unwrap_or(cart.header.regions.preferred());
        let mut g = Genesis {
            cpu: M68k::new(),
            z80: Z80::new(),
            sys: System::new(cart, region),
            z80_clock: 0,
            frame: 0,
            resample: Resampler::default(),
        };
        // a 6-button pad in both ports when the cart says it supports one (header $190 has '6')
        let six = g.sys.cart.header.devices.contains('6');
        g.sys.six_button = [six; 2];
        g.reset();
        g
    }

    /// The reset button (and power-on): the 68000 reads its vectors; the Z80 is held in reset.
    pub fn reset(&mut self) {
        self.sys.z80_reset = true;
        self.sys.z80_busreq = false;
        self.sys.reset_mapper();
        self.z80 = Z80::new();
        self.cpu.reset(&mut self.sys);
        self.z80_clock = self.sys.clock;
    }

    /// Lines in a frame.
    pub fn lines(&self) -> u32 {
        self.sys.lines()
    }

    /// Runs the 68000 (and the Z80 alongside) until the master clock reaches `until`.
    fn run_until(&mut self, until: u64) {
        while self.sys.clock < until {
            self.cpu.ipl = self.interrupt_level();
            self.cpu.step(&mut self.sys);
            self.run_z80();
        }
    }

    /// Catches the Z80 up with the 68000.
    fn run_z80(&mut self) {
        if self.sys.z80_reset_released {
            self.sys.z80_reset_released = false;
            self.z80 = Z80::new();
            self.z80_clock = self.z80_clock.max(self.sys.clock);
        }
        if !self.sys.z80_running() {
            self.z80_clock = self.z80_clock.max(self.sys.clock);
            return;
        }
        while self.z80_clock < self.sys.clock {
            let t = self.z80.step(&mut self.sys);
            self.z80_clock += t.max(1) as u64 * Z80_DIVIDER;
        }
    }

    /// Runs one frame: every scanline from the top of the active display to the end of V-blank,
    /// drawing each active line at its end. H-int at the end of each active line's display,
    /// V-int (and the Z80's interrupt, for a line) at the start of the first blank line.
    pub fn run_frame(&mut self) {
        let lines = self.lines();
        self.sys.vdp.latch_mode();
        self.sys.frame_start = self.sys.clock - self.sys.clock % LINE_CLOCKS;
        self.sys.vdp.frame_start = self.sys.frame_start;
        self.sys.vdp.lines = lines;
        let active = self.sys.vdp.active_lines();
        let interlace = self.sys.vdp.interlace2();
        if self.sys.vdp.reg[12] & 0x02 != 0 {
            self.sys.vdp.odd_frame = !self.sys.vdp.odd_frame;
        } else {
            self.sys.vdp.odd_frame = false;
        }
        for line in 0..lines {
            let start = self.sys.frame_start + line as u64 * LINE_CLOCKS;
            self.sys.vdp.vblank = line >= active && line < lines - 1;
            self.sys.vdp.hint_line(line);
            if line == active {
                self.sys.vdp.vint_pending = true;
                self.z80.int_line = true;
            } else if line == active + 1 {
                self.z80.int_line = false;
            }
            self.sys.vdp.hblank = false;
            if line == lines - 1 {
                // the VDP takes the next frame's width (register 12, H32/H40) on the line before
                // line 0, about 1000 master clocks in: r57shell's VDP Redraw Time tests 1 and 2
                // switch to H40 for 931-1082 there (seen) and until 920-932 (not seen)
                self.run_until(start + 1000);
                self.sys.vdp.next_h40 = Some(self.sys.vdp.h40_at(start + 1000));
            }
            self.run_until(start + HBLANK_AT);
            self.sys.vdp.hblank = true;
            self.sys.vdp_sync();
            if line < active {
                if interlace {
                    let y = (line * 2 + self.sys.vdp.odd_frame as u32) as usize;
                    self.sys.vdp.render_line(y);
                    // the other field's line keeps last frame's picture
                } else {
                    self.sys.vdp.render_line(line as usize);
                }
            }
            self.run_until(start + LINE_CLOCKS);
        }
        self.sys.sync_sound();
        self.frame += 1;
    }

    /// The rate [`Genesis::drain_audio`] delivers (default [`AUDIO_RATE`]; the mobile apps take
    /// 48 kHz).
    pub fn set_audio_rate(&mut self, rate: u32) {
        self.resample.rate = rate.max(1);
    }

    /// The sound made since the last call, stereo at the audio rate, appended to `out`.
    pub fn drain_audio(&mut self, out: &mut Vec<[i16; 2]>) {
        let master = if self.sys.region.pal() { MASTER_HZ_PAL } else { MASTER_HZ_NTSC };
        let step = (master << 32) / (ym2612::MASTER_PER_SAMPLE * self.resample.rate as u64);
        let src = &self.sys.ym.out;
        let r = &mut self.resample;
        let prev = r.prev;
        let at = |i: usize| if i == 0 { prev } else { src[i - 1] };
        let n = src.len() + 1;
        while (r.pos >> 32) as usize + 1 < n {
            let i = (r.pos >> 32) as usize;
            let f = (r.pos & 0xFFFF_FFFF) as i64;
            let (a, b) = (at(i), at(i + 1));
            let lerp = |x: i16, y: i16| (x as i64 + (((y as i64 - x as i64) * f) >> 32)) as i32;
            let (l, rr) = (lerp(a[0], b[0]), lerp(a[1], b[1]));
            out.push([r.high_pass(0, l), r.high_pass(1, rr)]);
            r.pos += step;
        }
        if let Some(&last) = src.last() {
            r.prev = last;
            r.pos -= (src.len() as u64) << 32;
        }
        self.sys.ym.out.clear();
    }

    /// The 68000's interrupt input: V-int (6), H-int (4), each when pending and enabled.
    fn interrupt_level(&self) -> u8 {
        let v = &self.sys.vdp;
        if v.vint_pending && v.vint_enabled() {
            6
        } else if v.hint_pending && v.hint_enabled() {
            4
        } else {
            0
        }
    }

    /// The displayed picture's size.
    pub fn display_size(&self) -> (u32, u32) {
        (self.sys.vdp.frame_w as u32, self.sys.vdp.frame_h as u32)
    }

    /// The displayed picture as RGBA8, row by row.
    pub fn display_rgba(&self, out: &mut Vec<u8>) {
        let (w, h) = (self.sys.vdp.frame_w, self.sys.vdp.frame_h);
        out.clear();
        out.reserve(w * h * 4);
        for p in &self.sys.vdp.frame[..w * h] {
            out.extend_from_slice(&p.to_le_bytes());
        }
    }

    /// Plugs a 6-button pad (true) or a 3-button pad into `port` (0 or 1). The default is a
    /// 6-button pad where the cart's header lists one, else a 3-button pad.
    pub fn set_six_button(&mut self, port: usize, six: bool) {
        if port < 2 {
            self.sys.six_button[port] = six;
        }
    }

    /// Pad `port`'s buttons, active-high: UP DOWN LEFT RIGHT B C A START (bits 0-7), then
    /// Z Y X MODE (bits 8-11).
    pub fn set_buttons(&mut self, port: usize, mask: u16) {
        if port < 2 {
            self.sys.pads[port] = mask;
        }
    }
}
