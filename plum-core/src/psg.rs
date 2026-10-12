//! The PSG: the SN76489-compatible sound generator in the VDP (the SN76489 datasheet; Sega's
//! Genesis manuals and the SMS Power hardware notes for Sega's variant). Three square-wave tones
//! and a noise channel, each with a 4-bit attenuation in 2 dB steps (15 is off).
//!
//! It runs at the Z80's clock (master / 15) divided by 16. A tone's 10-bit counter counts down
//! and flips the output each time it reloads. The noise channel shifts a 16-bit register (Sega's:
//! white noise taps bits 0 and 3, periodic noise feeds bit 0 back) at a fixed rate (clock / 512,
//! 1024 or 2048) or tone 3's; writing its control resets the register.
//!
//! Writes: a byte with bit 7 set latches a channel (bits 6-5) and a register (bit 4: volume) and
//! sets its low 4 bits; a byte with bit 7 clear sets a latched tone's high 6 bits (or, for a
//! latched volume or noise register, its low bits again).

/// Master clocks per PSG tick (the Z80's 15, then 16).
pub const MASTER_PER_TICK: u64 = 15 * 16;

/// Amplitudes for attenuations 0-15 (2 dB steps; 15 is silence): a full channel is three
/// quarters of a full FM channel in the mix.
const VOLUME: [i32; 16] = [3072, 2440, 1938, 1540, 1223, 971, 772, 613, 487, 387, 307, 244, 194, 154, 122, 0];

#[derive(Clone, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Psg {
    /// Tone periods (10 bits) and the noise control (3 bits).
    tone: [u16; 3],
    noise: u8,
    /// Attenuations, tones then noise.
    att: [u8; 4],
    /// The latched channel (0-3) and whether it is the volume.
    latch: u8,
    latch_volume: bool,
    counter: [u16; 4],
    /// Each channel's square output (the noise channel's is its shift clock).
    level: [bool; 4],
    lfsr: u16,
}

impl Default for Psg {
    fn default() -> Self {
        Self::new()
    }
}

impl Psg {
    pub fn new() -> Psg {
        Psg { tone: [0; 3], noise: 0, att: [15; 4], latch: 0, latch_volume: false, counter: [0; 4], level: [false; 4], lfsr: 0x8000 }
    }

    pub fn write(&mut self, v: u8) {
        if v & 0x80 != 0 {
            self.latch = v >> 5 & 3;
            self.latch_volume = v & 0x10 != 0;
            self.set(v as u16 & 15, false);
        } else {
            self.set(v as u16 & 0x3F, true);
        }
    }

    fn set(&mut self, d: u16, high: bool) {
        let c = self.latch as usize;
        if self.latch_volume {
            self.att[c] = (d & 15) as u8;
        } else if c < 3 {
            self.tone[c] = if high { (self.tone[c] & 15) | d << 4 } else { (self.tone[c] & 0x3F0) | d };
        } else {
            self.noise = (d & 7) as u8;
            self.lfsr = 0x8000;
        }
    }

    fn noise_period(&self) -> u16 {
        match self.noise & 3 {
            0 => 0x10,
            1 => 0x20,
            2 => 0x40,
            _ => self.tone[2],
        }
    }

    /// One tick (the clock / 16).
    pub fn tick(&mut self) {
        for c in 0..4 {
            if self.counter[c] > 0 {
                self.counter[c] -= 1;
            }
            if self.counter[c] == 0 {
                self.counter[c] = if c < 3 { self.tone[c] } else { self.noise_period() }.max(1);
                self.level[c] = !self.level[c];
                if c == 3 && self.level[3] {
                    let fb = if self.noise & 4 != 0 { (self.lfsr ^ self.lfsr >> 3) & 1 } else { self.lfsr & 1 };
                    self.lfsr = self.lfsr >> 1 | fb << 15;
                }
            }
        }
    }

    /// The mixed output now, mono.
    pub fn output(&self) -> i32 {
        let mut s = 0;
        for c in 0..3 {
            // a period of 0 or 1 holds the output high (sample playback uses it)
            let up = self.level[c] || self.tone[c] <= 1;
            s += if up { VOLUME[self.att[c] as usize] } else { -VOLUME[self.att[c] as usize] };
        }
        let v = VOLUME[self.att[3] as usize];
        s + if self.lfsr & 1 != 0 { v } else { -v }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_at_its_period() {
        let mut p = Psg::new();
        p.write(0x80 | 0x0E); // tone 0, low 4 bits: 0xFE
        p.write(0x0F); // high 6 bits
        p.write(0x90); // tone 0 full volume
        p.write(0xBF); // tone 1 off
        p.write(0xDF); // tone 2 off
        p.write(0xFF); // noise off
        let mut flips = 0;
        let mut last = p.output();
        for _ in 0..0xFE * 20 {
            p.tick();
            let o = p.output();
            if o != last {
                flips += 1;
            }
            last = o;
        }
        assert_eq!(flips, 20, "one flip every period");
    }

    #[test]
    fn silent_at_attenuation_15() {
        let mut p = Psg::new();
        p.write(0x81);
        p.write(0x01);
        for _ in 0..1000 {
            p.tick();
            assert_eq!(p.output(), 0);
        }
    }

    #[test]
    fn white_noise_is_not_periodic_like_a_tone() {
        let mut p = Psg::new();
        p.write(0xE4); // white noise, clock / 512
        p.write(0xF0); // noise full volume
        let mut ones = 0;
        for _ in 0..0x10 * 2 * 1000 {
            p.tick();
            ones += (p.output() > 0) as u32;
        }
        let total = 0x10 * 2 * 1000;
        assert!(ones > total * 3 / 10 && ones < total * 7 / 10, "{ones} of {total}");
        assert_ne!(p.lfsr, 0x8000);
        p.write(0xE4);
        assert_eq!(p.lfsr, 0x8000, "a noise write resets the register");
    }
}
