//! The YM2612 as the Genesis sees it: its two register parts (an address latch each), the
//! timers and the status byte (the YM2612 / OPN family manuals, "Timer A", "Timer B", register
//! 27h). The FM synthesis, the OPN core, arrives at M4 behind the register writes this keeps.
//!
//! The chip runs at the 68000's clock (master / 7) and makes a sample every 144 of its clocks.
//! Timer A counts samples and overflows after 1024 - A of them; timer B counts every 16th sample
//! and overflows after 256 - B of those. Register 27h: bit 0 / 1 load (run) timer A / B, bit 2 /
//! 3 let its overflow raise its status flag, bit 4 / 5 clear the flag. Status bit 0 is timer A's
//! flag, bit 1 timer B's, bit 7 busy (never set here: writes take effect at once). The chip's
//! IRQ output is not connected on the Genesis.

/// Master clocks per YM2612 sample (7 per chip clock, 144 chip clocks per sample).
pub const MASTER_PER_SAMPLE: u64 = 7 * 144;

#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Ym2612 {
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
    /// The master clock the timers have been run to.
    synced: u64,
}

impl Default for Ym2612 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2612 {
    pub fn new() -> Ym2612 {
        Ym2612 {
            latch: [0; 2],
            regs: vec![0; 512],
            timer_a: 0,
            timer_b: 0,
            control: 0,
            left_a: 1024,
            left_b: 256 * 16,
            status: 0,
            synced: 0,
        }
    }

    fn period_a(&self) -> u32 {
        1024 - self.timer_a as u32
    }

    fn period_b(&self) -> u32 {
        (256 - self.timer_b as u32) * 16
    }

    /// Runs the timers to master clock `clock`.
    pub fn sync(&mut self, clock: u64) {
        if clock <= self.synced {
            return;
        }
        let samples = (clock - self.synced) / MASTER_PER_SAMPLE;
        self.synced += samples * MASTER_PER_SAMPLE;
        let n = samples.min(u32::MAX as u64) as u32;
        if self.control & 1 != 0 {
            let (left, over) = Self::count(self.left_a, self.period_a(), n);
            self.left_a = left;
            if over && self.control & 4 != 0 {
                self.status |= 1;
            }
        }
        if self.control & 2 != 0 {
            let (left, over) = Self::count(self.left_b, self.period_b(), n);
            self.left_b = left;
            if over && self.control & 8 != 0 {
                self.status |= 2;
            }
        }
    }

    /// A counter with `left` samples to go and reloading at `period`, after `n` samples: what is
    /// left, and whether it overflowed.
    fn count(left: u32, period: u32, n: u32) -> (u32, bool) {
        if n < left { (left - n, false) } else { (period - (n - left) % period, true) }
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
        if part != 0 {
            return;
        }
        match reg {
            0x24 => self.timer_a = (self.timer_a & 3) | (v as u16) << 2,
            0x25 => self.timer_a = (self.timer_a & 0x3FC) | (v as u16 & 3),
            0x26 => self.timer_b = v,
            0x27 => {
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
            }
            _ => {}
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
