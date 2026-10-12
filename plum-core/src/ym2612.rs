//! The YM2612 as the Genesis sees it: its two register parts (an address latch each), the
//! timers, the status byte, channel 3's special and CSM modes, the DAC and the Model 1 output
//! stage, around the OPN core (`crate::opn`, which makes the FM) (the YM2612 / OPN family
//! manuals, "Timer A", "Timer B", register 27h, "DAC").
//!
//! The chip runs at the 68000's clock (master / 7) and makes a sample every 144 of its clocks.
//! Timer A counts samples and overflows after 1024 - A of them; timer B counts every 16th sample
//! and overflows after 256 - B of those. Register 27h: bit 0 / 1 load (run) timer A / B, bit 2 /
//! 3 let its overflow raise its status flag, bit 4 / 5 clear the flag, bits 6-7 channel 3's mode
//! (01 special: per-operator frequencies; 10 CSM: special, and timer A's overflow keys channel 3's
//! operators on for a sample). Status bit 0 is timer A's flag, bit 1 timer B's, bit 7 busy (never
//! set here: writes take effect at once). The chip's IRQ output is not connected on the Genesis.
//!
//! The DAC (2Ah data, 2Bh bit 7 enable) replaces channel 6's FM with an unsigned 8-bit sample.
//! Output: each channel's 9-bit value goes through the Model 1's DAC, whose steps away from zero
//! leave a gap around it (the "ladder effect", Plutiedev / SpritesMind measurements: +4 above
//! zero, -4 below, of 9 bits), then to the left and right sums its B4h bits allow.

use crate::opn::{CHANNELS, Opn};

/// Master clocks per YM2612 sample (7 per chip clock, 144 chip clocks per sample).
pub const MASTER_PER_SAMPLE: u64 = 7 * 144;

/// Samples kept for the frontend before the oldest are dropped (about a second).
const KEEP: usize = 1 << 16;

#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Ym2612 {
    pub opn: Opn,
    /// The address latch of part 1 (registers 21h-B7h, channels 1-3) and part 2 (channels 4-6).
    latch: [u8; 2],
    /// Every register written, part 1 then part 2 (256 each).
    pub regs: Vec<u8>,
    timer_a: u16,
    timer_b: u8,
    /// Register 27h.
    control: u8,
    /// Samples left before each timer overflows.
    left_a: u32,
    left_b: u32,
    status: u8,
    dac: u8,
    dac_on: bool,
    /// Channel 3's operators as register 28h last keyed them (a CSM pulse returns to these).
    ch3_keys: u8,
    csm_pulse: bool,
    /// The master clock the chip has been run to.
    synced: u64,
    /// Stereo samples made since the frontend last took them, at the chip's rate.
    #[cfg_attr(feature = "savestate", serde(skip))]
    pub out: Vec<[i16; 2]>,
}

impl Default for Ym2612 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2612 {
    pub fn new() -> Ym2612 {
        Ym2612 {
            opn: Opn::new(),
            latch: [0; 2],
            regs: vec![0; 512],
            timer_a: 0,
            timer_b: 0,
            control: 0,
            left_a: 1024,
            left_b: 256 * 16,
            status: 0,
            dac: 0x80,
            dac_on: false,
            ch3_keys: 0,
            csm_pulse: false,
            synced: 0,
            out: Vec::with_capacity(KEEP),
        }
    }

    fn period_a(&self) -> u32 {
        1024 - self.timer_a as u32
    }

    fn period_b(&self) -> u32 {
        (256 - self.timer_b as u32) * 16
    }

    /// Runs the chip to master clock `clock`.
    pub fn sync(&mut self, clock: u64) {
        while self.synced + MASTER_PER_SAMPLE <= clock {
            self.synced += MASTER_PER_SAMPLE;
            self.sample();
        }
    }

    /// One sample: the timers (and a CSM key pulse), the FM, the output stage.
    fn sample(&mut self) {
        let mut a_over = false;
        if self.control & 1 != 0 {
            self.left_a -= 1;
            if self.left_a == 0 {
                self.left_a = self.period_a();
                a_over = true;
                if self.control & 4 != 0 {
                    self.status |= 1;
                }
            }
        }
        if self.control & 2 != 0 {
            self.left_b -= 1;
            if self.left_b == 0 {
                self.left_b = self.period_b();
                if self.control & 8 != 0 {
                    self.status |= 2;
                }
            }
        }
        if self.csm_pulse {
            self.csm_pulse = false;
            self.opn.key(2, self.ch3_keys);
        }
        if a_over && self.control >> 6 == 2 {
            self.opn.key(2, 0x0F);
            self.csm_pulse = true;
        }
        self.opn.clock();
        let (mut l, mut r) = (0i32, 0i32);
        for ch in 0..CHANNELS {
            let o = if ch == 5 && self.dac_on { (self.dac as i32 - 128) << 1 } else { self.opn.output(ch) as i32 };
            let o = if o >= 0 { o + 4 } else { o - 4 };
            let (pl, pr) = self.opn.pan(ch);
            if pl {
                l += o;
            }
            if pr {
                r += o;
            }
        }
        // a full channel is 4 KB of 16 bits; six at once (rare) fill it, the PSG on top clips
        self.out.push([(l * 16).clamp(i16::MIN as i32, i16::MAX as i32) as i16, (r * 16).clamp(i16::MIN as i32, i16::MAX as i32) as i16]);
    }

    /// Drops the oldest samples when the frontend has not taken them for a while.
    pub fn trim(&mut self) {
        if self.out.len() >= KEEP {
            self.out.drain(..KEEP / 2);
        }
    }

    /// The status byte at master clock `clock`.
    pub fn status(&mut self, clock: u64) -> u8 {
        self.sync(clock);
        self.status
    }

    /// A write to port `port` (0-3: part 1 address, part 1 data, part 2 address, part 2 data) at
    /// master clock `clock`.
    pub fn write(&mut self, port: u8, v: u8, clock: u64) {
        self.sync(clock);
        let part = (port >> 1 & 1) as usize;
        if port & 1 == 0 {
            self.latch[part] = v;
            return;
        }
        let reg = self.latch[part];
        self.regs[part * 256 + reg as usize] = v;
        match (part, reg) {
            (0, 0x24) => self.timer_a = (self.timer_a & 3) | (v as u16) << 2,
            (0, 0x25) => self.timer_a = (self.timer_a & 0x3FC) | (v as u16 & 3),
            (0, 0x26) => self.timer_b = v,
            (0, 0x27) => {
                // a timer starting counts its period afresh
                if v & 1 != 0 && self.control & 1 == 0 {
                    self.left_a = self.period_a();
                }
                if v & 2 != 0 && self.control & 2 == 0 {
                    self.left_b = self.period_b();
                }
                if v & 0x10 != 0 {
                    self.status &= !1;
                }
                if v & 0x20 != 0 {
                    self.status &= !2;
                }
                self.control = v;
                self.opn.set_ch3_special(v & 0xC0 != 0);
            }
            (0, 0x2A) => self.dac = v,
            (0, 0x2B) => self.dac_on = v & 0x80 != 0,
            (0, 0x28) => {
                if v & 7 == 2 {
                    self.ch3_keys = v >> 4;
                }
                self.opn.write(0, reg, v);
            }
            _ => self.opn.write(part, reg, v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = MASTER_PER_SAMPLE;

    fn reg(y: &mut Ym2612, r: u8, v: u8, clock: u64) {
        y.write(0, r, clock);
        y.write(1, v, clock);
    }

    #[test]
    fn timer_a_overflows_after_1024_minus_a_samples() {
        let mut y = Ym2612::new();
        reg(&mut y, 0x24, 0xFF, 0); // A = 3FCh | 1 = 3FDh: 3 samples
        reg(&mut y, 0x25, 0x01, 0);
        reg(&mut y, 0x27, 0x05, 0); // load and enable A
        assert_eq!(y.status(2 * S), 0);
        assert_eq!(y.status(3 * S), 1);
        reg(&mut y, 0x27, 0x15, 3 * S); // clear the flag, keep running
        assert_eq!(y.status(5 * S), 0);
        assert_eq!(y.status(6 * S), 1, "reloaded: 3 more samples");
    }

    #[test]
    fn timer_b_counts_every_16_samples_and_needs_its_enable() {
        let mut y = Ym2612::new();
        reg(&mut y, 0x26, 0xFE, 0); // 2 ticks = 32 samples
        reg(&mut y, 0x27, 0x02, 0); // load B, flag not enabled
        assert_eq!(y.status(100 * S), 0);
        reg(&mut y, 0x27, 0x0A, 100 * S); // enabled; B kept running (no reload)
        // B overflowed at 32, 64, 96; the next at 128
        assert_eq!(y.status(127 * S), 0);
        assert_eq!(y.status(128 * S), 2);
    }

    #[test]
    fn a_stopped_timer_does_not_count() {
        let mut y = Ym2612::new();
        reg(&mut y, 0x27, 0x0C, 0); // enabled, not loaded
        assert_eq!(y.status(1_000_000 * S), 0);
    }

    #[test]
    fn part_2_registers_are_kept_apart() {
        let mut y = Ym2612::new();
        y.write(2, 0x30, 0);
        y.write(3, 0x71, 0);
        reg(&mut y, 0x30, 0x12, 0);
        assert_eq!((y.regs[0x30], y.regs[0x130]), (0x12, 0x71));
    }
}
