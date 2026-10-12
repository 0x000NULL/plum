//! The OPN FM core: Yamaha's FM synthesis as the YM2612 (and the YM2203/YM2608/YM2610 family) make
//! it. Six channels of four operators each, with the phase generator (F-number, block, detune,
//! multiple), the envelope generator (attack, decay, sustain, release, key scaling, SSG-EG), the
//! LFO (amplitude and phase modulation), feedback and the eight algorithms.
//!
//! Self-contained: it depends on `core` only (plus serde under the `savestate` feature), so other
//! cores copy this directory (`mod.rs`, `tables.rs`) as it is. What a particular chip adds around
//! it stays outside: the timers and the busy flag, the CSM and channel 3 wiring (this core takes
//! the mode through [`Opn::set_ch3_special`] and key pulses through [`Opn::key`]), the DAC and the
//! output stage.
//!
//! Interface: [`Opn::write`] takes a register write (part 0 or 1, register, value) for the FM
//! registers 22h (LFO), 28h (key on/off) and 30h-B6h; [`Opn::clock`] makes one sample (144 chip
//! clocks on the YM2612); [`Opn::output`] is each channel's 9-bit output of the last sample and
//! [`Opn::pan`] its left/right enables.
//!
//! Sources: the YM2612 and YM2608 (OPNA) application manuals (registers, the detune table, the
//! LFO rates and depths, the SSG-EG shapes, key scaling); published die analyses of the Yamaha
//! OPL/OPN family (the log-sine and exponent tables, the envelope counter and its increments,
//! 10-bit attenuation, 14-bit operator output, modulation by the output shifted right once).
//! No emulator's source.

mod tables;

use tables::{EXP, LOGSIN};

/// Channels, operators per channel.
pub const CHANNELS: usize = 6;
pub const OPERATORS: usize = 4;

/// The detune table (YM2608 manual): phase increments added (DT 1-3) or subtracted (DT 5-7) by key
/// code 0-31.
const DETUNE: [[u8; 32]; 4] = [
    [0; 32],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 8, 8],
    [1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 16, 16, 16],
    [2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 20, 22, 22, 22, 22],
];

/// The envelope's increments for rates 0-47 by rate & 3, over the counter's eight steps.
const EG_SLOW: [[u8; 8]; 4] = [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];

/// Rates 48-59 by rate & 3, doubled for every four rates above 48; 60-63 add 8 each step.
const EG_FAST: [[u8; 8]; 4] = [[1, 1, 1, 1, 1, 1, 1, 1], [1, 1, 1, 2, 1, 1, 1, 2], [1, 2, 1, 2, 1, 2, 1, 2], [1, 2, 2, 2, 1, 2, 2, 2]];

/// Samples per LFO step for register 22h's frequencies (3.98, 5.56, 6.02, 6.37, 6.88, 9.63, 48.1
/// and 72.2 Hz at the YM2612's 53.267 kHz).
const LFO_PERIOD: [u32; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

/// AMS: how far right the LFO's 0-126 amplitude goes before it adds to the attenuation (0, 1.4,
/// 5.9 and 11.8 dB at full swing).
const AMS_SHIFT: [u32; 4] = [8, 3, 1, 0];

/// FMS: the frequency swing at the LFO's peak, in 1/4096ths of the F-number (0, 3.4, 6.7, 10, 14,
/// 20, 40 and 80 cents).
const FMS_DEPTH: [u32; 8] = [0, 8, 16, 24, 33, 48, 97, 197];

/// Registers 30h-9Fh address the operators in the order S1, S3, S2, S4.
const SLOT_OP: [usize; 4] = [0, 2, 1, 3];

/// The highest attenuation (silence).
const MAX_ATT: u16 = 0x3FF;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
enum Phase {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
struct Operator {
    // registers
    dt: u8,
    mul: u8,
    tl: u8,
    ks: u8,
    ar: u8,
    am: bool,
    d1r: u8,
    d2r: u8,
    sl: u8,
    rr: u8,
    ssg: u8,
    // state
    /// The phase accumulator, 20 bits (the top 10 index the wave).
    phase: u32,
    /// The envelope's attenuation, 10 bits (0 loudest).
    att: u16,
    eg: Phase,
    key: bool,
    /// SSG-EG: the output is inverted, and a held level once a holding shape ends (true: loud).
    ssg_inv: bool,
    ssg_hold: Option<bool>,
}

impl Default for Operator {
    fn default() -> Self {
        Operator {
            dt: 0,
            mul: 0,
            tl: 0,
            ks: 0,
            ar: 0,
            am: false,
            d1r: 0,
            d2r: 0,
            sl: 0,
            rr: 0,
            ssg: 0,
            phase: 0,
            att: MAX_ATT,
            eg: Phase::Release,
            key: false,
            ssg_inv: false,
            ssg_hold: None,
        }
    }
}

impl Operator {
    fn ssg_on(&self) -> bool {
        self.ssg & 8 != 0
    }

    /// The output is inverted: SSG-EG's attack bit, flipped by the alternating shapes.
    fn ssg_inverted(&self) -> bool {
        self.ssg_on() && (self.ssg_inv ^ (self.ssg & 4 != 0))
    }

    /// The attenuation the envelope gives, before TL and AM.
    fn eg_level(&self) -> u16 {
        match self.ssg_hold {
            Some(true) if self.ssg_on() && self.eg != Phase::Release => 0,
            Some(false) if self.ssg_on() && self.eg != Phase::Release => MAX_ATT,
            _ if self.ssg_inverted() && self.eg != Phase::Release => (0x200u16.wrapping_sub(self.att)) & MAX_ATT,
            _ => self.att,
        }
    }

    fn key_on(&mut self, kc: u32) {
        if self.key {
            return;
        }
        self.key = true;
        self.phase = 0;
        self.ssg_inv = false;
        self.ssg_hold = None;
        self.eg = Phase::Attack;
        if rate(self.ar, self.ks, kc) >= 62 {
            self.att = 0;
            self.eg = Phase::Decay;
        }
    }

    fn key_off(&mut self) {
        if !self.key {
            return;
        }
        self.key = false;
        // the release starts from the level the listener hears
        self.att = self.eg_level();
        self.ssg_hold = None;
        self.ssg_inv = false;
        self.eg = Phase::Release;
    }

    /// One envelope step (every third sample), `counter` the envelope's global counter.
    fn eg_step(&mut self, kc: u32, counter: u32) {
        if self.ssg_on() && self.eg != Phase::Release && self.ssg_hold.is_none() && self.att >= 0x200 {
            // the end of an SSG-EG pass
            let (alternate, hold) = (self.ssg & 2 != 0, self.ssg & 1 != 0);
            if hold {
                // a pass ends quiet; an inverted one ends loud; alternating flips the held level
                self.ssg_hold = Some(self.ssg_inverted() ^ alternate);
            } else {
                if alternate {
                    self.ssg_inv = !self.ssg_inv;
                }
                self.att = 0;
                self.eg = Phase::Decay;
            }
        }
        let r = match self.eg {
            Phase::Attack => rate(self.ar, self.ks, kc),
            Phase::Decay => rate(self.d1r, self.ks, kc),
            Phase::Sustain => rate(self.d2r, self.ks, kc),
            Phase::Release => rate(self.rr * 2 + 1, self.ks, kc),
        };
        let inc = eg_increment(r, counter);
        match self.eg {
            Phase::Attack => {
                if r >= 62 {
                    self.att = 0;
                } else if inc > 0 && self.att > 0 {
                    let a = self.att as i32;
                    self.att = (a + ((!a * inc as i32) >> 4)).max(0) as u16;
                }
                if self.att == 0 {
                    self.eg = Phase::Decay;
                }
            }
            _ => {
                let inc = if self.ssg_on() && self.eg != Phase::Release { if self.att < 0x200 { inc * 4 } else { 0 } } else { inc };
                self.att = (self.att as u32 + inc).min(MAX_ATT as u32) as u16;
                if self.eg == Phase::Decay && self.att >= sustain_level(self.sl) {
                    self.eg = Phase::Sustain;
                }
            }
        }
    }

    /// The operator's output for a phase offset (modulation, in wave steps) and an AM
    /// attenuation: 14 bits signed.
    fn output(&self, modulation: i32, am: u32) -> i32 {
        let mut att = self.eg_level() as u32 + ((self.tl as u32) << 3);
        if self.am {
            att += am;
        }
        let att = att.min(MAX_ATT as u32);
        let p = ((self.phase >> 10) as i32 + modulation) & 0x3FF;
        let q = (p & 0xFF) as usize;
        let level = LOGSIN[if p & 0x100 != 0 { 255 - q } else { q }] as u32 + (att << 2);
        let shift = level >> 8;
        let mag = if shift >= 13 { 0 } else { (((EXP[255 - (level & 0xFF) as usize] as u32) | 0x400) << 2) >> shift } as i32;
        if p & 0x200 != 0 { -mag } else { mag }
    }
}

/// The attenuation a decay ends at: SL in 3 dB steps, 15 meaning 93 dB.
fn sustain_level(sl: u8) -> u16 {
    if sl == 15 { 0x3E0 } else { (sl as u16) << 5 }
}

/// The envelope rate (0-63) for a rate register (0-31), with key scaling.
fn rate(r: u8, ks: u8, kc: u32) -> u32 {
    if r == 0 { 0 } else { (2 * r as u32 + (kc >> (3 - ks as u32))).min(63) }
}

/// What a rate adds to the attenuation at envelope counter `counter`.
fn eg_increment(rate: u32, counter: u32) -> u32 {
    if rate == 0 {
        return 0;
    }
    let shift = 11u32.saturating_sub(rate >> 2);
    if counter & ((1 << shift) - 1) != 0 {
        return 0;
    }
    let step = ((counter >> shift) & 7) as usize;
    match rate {
        0..=47 => EG_SLOW[(rate & 3) as usize][step] as u32,
        48..=59 => (EG_FAST[(rate & 3) as usize][step] as u32) << ((rate >> 2) - 12),
        _ => 8,
    }
}

/// The key code (block and the top F-number bits): what detune and key scaling follow.
fn key_code(fnum: u16, block: u8) -> u32 {
    let f = |b: u16| (fnum >> b) as u32 & 1;
    let n3 = (f(10) & (f(9) | f(8) | f(7))) | ((f(10) ^ 1) & f(9) & f(8) & f(7));
    (block as u32) << 2 | f(10) << 1 | n3
}

/// The phase increment for an F-number (up to 12 bits after the LFO), block, key code, detune and
/// multiple: 20 bits.
fn phase_increment(fnum: u32, block: u8, kc: u32, dt: u8, mul: u8) -> u32 {
    let mut base = (fnum << block) >> 1;
    let d = DETUNE[(dt & 3) as usize][kc as usize] as u32;
    base = if dt & 4 != 0 { base.wrapping_sub(d) } else { base + d } & 0x1FFFF;
    (if mul == 0 { base >> 1 } else { base * mul as u32 }) & 0xFFFFF
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
struct Channel {
    ops: [Operator; OPERATORS],
    fnum: u16,
    block: u8,
    fb: u8,
    alg: u8,
    ams: u8,
    fms: u8,
    left: bool,
    right: bool,
    /// Operator 1's last two outputs (feedback).
    fb_out: [i32; 2],
    /// The last sample's output, 9 bits signed.
    out: i16,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            ops: [Operator::default(); OPERATORS],
            fnum: 0,
            block: 0,
            fb: 0,
            alg: 0,
            ams: 0,
            fms: 0,
            left: true,
            right: true,
            fb_out: [0; 2],
            out: 0,
        }
    }
}

/// The FM part of an OPN chip.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Opn {
    ch: [Channel; CHANNELS],
    /// The F-number high byte latches (A4h-A6h) of each part, and channel 3's (ACh-AEh).
    latch: [u8; 2],
    ch3_latch: u8,
    /// Channel 3's per-operator frequencies (A8h-AAh: operators 3, 1, 2), used in its special mode.
    ch3_fnum: [u16; 3],
    ch3_block: [u8; 3],
    ch3_special: bool,
    lfo_on: bool,
    lfo_rate: u8,
    lfo_count: u32,
    /// The LFO's position, 0-127.
    lfo_step: u32,
    /// Samples since the last envelope step (0-2), and the envelope counter.
    eg_div: u8,
    eg_counter: u32,
}

impl Default for Opn {
    fn default() -> Self {
        Self::new()
    }
}

impl Opn {
    pub fn new() -> Opn {
        Opn {
            ch: [Channel::default(); CHANNELS],
            latch: [0; 2],
            ch3_latch: 0,
            ch3_fnum: [0; 3],
            ch3_block: [0; 3],
            ch3_special: false,
            lfo_on: false,
            lfo_rate: 0,
            lfo_count: 0,
            lfo_step: 0,
            eg_div: 0,
            eg_counter: 0,
        }
    }

    /// An FM register write: `part` 0 (channels 1-3, and the global registers) or 1 (channels
    /// 4-6). Registers outside 22h, 28h and 30h-B6h (the timers, the DAC, the SSG and ADPCM of
    /// other chips) are not this core's and are ignored.
    pub fn write(&mut self, part: usize, reg: u8, v: u8) {
        let part = part & 1;
        match reg {
            0x22 if part == 0 => {
                self.lfo_on = v & 8 != 0;
                self.lfo_rate = v & 7;
                if !self.lfo_on {
                    self.lfo_step = 0;
                    self.lfo_count = 0;
                }
            }
            0x28 if part == 0 => {
                if v & 3 != 3 {
                    let ch = (v & 3) as usize + if v & 4 != 0 { 3 } else { 0 };
                    self.key(ch, v >> 4);
                }
            }
            0x30..=0x9F => {
                if reg & 3 == 3 {
                    return;
                }
                let ch = (reg & 3) as usize + part * 3;
                let op = &mut self.ch[ch].ops[SLOT_OP[(reg >> 2 & 3) as usize]];
                match reg & 0xF0 {
                    0x30 => {
                        op.dt = v >> 4 & 7;
                        op.mul = v & 15;
                    }
                    0x40 => op.tl = v & 0x7F,
                    0x50 => {
                        op.ks = v >> 6;
                        op.ar = v & 31;
                    }
                    0x60 => {
                        op.am = v & 0x80 != 0;
                        op.d1r = v & 31;
                    }
                    0x70 => op.d2r = v & 31,
                    0x80 => {
                        op.sl = v >> 4;
                        op.rr = v & 15;
                    }
                    _ => op.ssg = v & 15,
                }
            }
            0xA0..=0xA2 => {
                let c = &mut self.ch[(reg & 3) as usize + part * 3];
                c.fnum = ((self.latch[part] as u16 & 7) << 8) | v as u16;
                c.block = self.latch[part] >> 3 & 7;
            }
            0xA4..=0xA6 => self.latch[part] = v & 0x3F,
            0xA8..=0xAA if part == 0 => {
                let i = (reg - 0xA8) as usize;
                self.ch3_fnum[i] = ((self.ch3_latch as u16 & 7) << 8) | v as u16;
                self.ch3_block[i] = self.ch3_latch >> 3 & 7;
            }
            0xAC..=0xAE if part == 0 => self.ch3_latch = v & 0x3F,
            0xB0..=0xB2 => {
                let c = &mut self.ch[(reg & 3) as usize + part * 3];
                c.fb = v >> 3 & 7;
                c.alg = v & 7;
            }
            0xB4..=0xB6 => {
                let c = &mut self.ch[(reg & 3) as usize + part * 3];
                c.left = v & 0x80 != 0;
                c.right = v & 0x40 != 0;
                c.ams = v >> 4 & 3;
                c.fms = v & 7;
            }
            _ => {}
        }
    }

    /// Keys channel `ch`'s operators on or off: bit 0 operator 1 to bit 3 operator 4 (what
    /// register 28h does, and a CSM key pulse).
    pub fn key(&mut self, ch: usize, mask: u8) {
        if ch >= CHANNELS {
            return;
        }
        for i in 0..OPERATORS {
            let (fnum, block) = self.op_frequency(ch, i);
            let kc = key_code(fnum, block);
            let op = &mut self.ch[ch].ops[i];
            if mask >> i & 1 != 0 { op.key_on(kc) } else { op.key_off() }
        }
    }

    /// Channel 3's special mode (register 27h bits 6-7 non-zero on the YM2612): its operators 1-3
    /// take their own frequencies from A8h-AEh.
    pub fn set_ch3_special(&mut self, on: bool) {
        self.ch3_special = on;
    }

    /// Channel `ch`'s output of the last sample: 9 bits signed (-256 to 255).
    pub fn output(&self, ch: usize) -> i16 {
        self.ch[ch].out
    }

    /// Channel `ch`'s left and right output enables (register B4h).
    pub fn pan(&self, ch: usize) -> (bool, bool) {
        (self.ch[ch].left, self.ch[ch].right)
    }

    /// The F-number and block operator `op` of channel `ch` plays at.
    fn op_frequency(&self, ch: usize, op: usize) -> (u16, u8) {
        if ch == 2 && self.ch3_special && op < 3 {
            // A8h is operator 3's, A9h operator 1's, AAh operator 2's
            let i = [1, 2, 0][op];
            (self.ch3_fnum[i], self.ch3_block[i])
        } else {
            (self.ch[ch].fnum, self.ch[ch].block)
        }
    }

    /// The LFO's amplitude, 0-126 (a triangle).
    fn lfo_am(&self) -> u32 {
        let s = self.lfo_step;
        (if s & 64 != 0 { 63 - (s & 63) } else { s & 63 }) * 2
    }

    /// The LFO's frequency swing, -7 to 7 (a triangle over 32 positions, a quarter in 8 steps).
    fn lfo_pm(&self) -> i32 {
        let s = self.lfo_step >> 2;
        let q = (s & 7) as i32;
        let v = if s & 8 != 0 { 7 - q } else { q };
        if s & 16 != 0 { -v } else { v }
    }

    /// Makes one sample: the LFO, the envelopes (every third sample), then each channel.
    pub fn clock(&mut self) {
        if self.lfo_on {
            self.lfo_count += 1;
            if self.lfo_count >= LFO_PERIOD[self.lfo_rate as usize] {
                self.lfo_count = 0;
                self.lfo_step = (self.lfo_step + 1) & 127;
            }
        }
        self.eg_div += 1;
        if self.eg_div == 3 {
            self.eg_div = 0;
            self.eg_counter = (self.eg_counter + 1) & 0xFFF;
            for ch in 0..CHANNELS {
                for op in 0..OPERATORS {
                    let (fnum, block) = self.op_frequency(ch, op);
                    let kc = key_code(fnum, block);
                    let counter = self.eg_counter;
                    self.ch[ch].ops[op].eg_step(kc, counter);
                }
            }
        }
        let (am_wave, pm) = (self.lfo_am(), self.lfo_pm());
        for ch in 0..CHANNELS {
            // the phase generators
            for op in 0..OPERATORS {
                let (fnum, block) = self.op_frequency(ch, op);
                let kc = key_code(fnum, block);
                let c = &self.ch[ch];
                let f = if c.fms != 0 && self.lfo_on {
                    let swing = (fnum as i64 * FMS_DEPTH[c.fms as usize] as i64 * pm as i64) / (7 * 4096);
                    (fnum as i64 + swing).clamp(0, 0xFFF) as u32
                } else {
                    fnum as u32
                };
                let o = &mut self.ch[ch].ops[op];
                o.phase = (o.phase + phase_increment(f, block, kc, o.dt, o.mul)) & 0xFFFFF;
            }
            let c = &mut self.ch[ch];
            let am = am_wave >> AMS_SHIFT[c.ams as usize];
            let fbm = if c.fb != 0 { (c.fb_out[0] + c.fb_out[1]) >> (10 - c.fb as i32) } else { 0 };
            let [op1, op2, op3, op4] = &c.ops;
            let o1 = op1.output(fbm, am);
            let sum = match c.alg {
                0 => {
                    let o2 = op2.output(o1 >> 1, am);
                    let o3 = op3.output(o2 >> 1, am);
                    op4.output(o3 >> 1, am)
                }
                1 => {
                    let o2 = op2.output(0, am);
                    let o3 = op3.output((o1 + o2) >> 1, am);
                    op4.output(o3 >> 1, am)
                }
                2 => {
                    let o2 = op2.output(0, am);
                    let o3 = op3.output(o2 >> 1, am);
                    op4.output((o1 + o3) >> 1, am)
                }
                3 => {
                    let o2 = op2.output(o1 >> 1, am);
                    let o3 = op3.output(0, am);
                    op4.output((o2 + o3) >> 1, am)
                }
                4 => {
                    let o2 = op2.output(o1 >> 1, am);
                    let o3 = op3.output(0, am);
                    o2 + op4.output(o3 >> 1, am)
                }
                5 => op2.output(o1 >> 1, am) + op3.output(o1 >> 1, am) + op4.output(o1 >> 1, am),
                6 => op2.output(o1 >> 1, am) + op3.output(0, am) + op4.output(0, am),
                _ => o1 + op2.output(0, am) + op3.output(0, am) + op4.output(0, am),
            };
            c.fb_out = [o1, c.fb_out[0]];
            c.out = (sum.clamp(-8192, 8191) >> 5) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel set to one sine carrier: algorithm 7, operator 4 at full level, the others
    /// silent, instant attack, no decay.
    fn sine(o: &mut Opn, ch: usize, fnum: u16, block: u8) {
        let (part, c) = (ch / 3, (ch % 3) as u8);
        o.write(part, 0xB0 + c, 0x07);
        o.write(part, 0xB4 + c, 0xC0);
        for slot in 0..4u8 {
            let r = slot * 4 + c;
            o.write(part, 0x30 + r, 0x01); // MUL 1
            o.write(part, 0x40 + r, if slot == 3 { 0 } else { 0x7F });
            o.write(part, 0x50 + r, 0x1F); // AR 31
            o.write(part, 0x60 + r, 0);
            o.write(part, 0x70 + r, 0);
            o.write(part, 0x80 + r, 0x0F); // SL 0, RR 15
        }
        o.write(part, 0xA4 + c, block << 3 | (fnum >> 8) as u8);
        o.write(part, 0xA0 + c, fnum as u8);
    }

    fn run(o: &mut Opn, ch: usize, n: usize) -> Vec<i16> {
        (0..n)
            .map(|_| {
                o.clock();
                o.output(ch)
            })
            .collect()
    }

    fn rising_crossings(s: &[i16]) -> usize {
        s.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count()
    }

    #[test]
    fn silent_until_keyed() {
        let mut o = Opn::new();
        sine(&mut o, 0, 0x43B, 4);
        assert!(run(&mut o, 0, 1000).iter().all(|&s| s == 0));
    }

    #[test]
    fn a_sine_at_the_pitch_its_f_number_gives() {
        // f = fnum * 2^(block - 1) * rate / 2^20 (YM2612 manual: F-number = 144 f 2^20 / fM / 2^(B-1)):
        // 0x43B at block 4 is 440 Hz at 53267 Hz
        let mut o = Opn::new();
        sine(&mut o, 0, 0x43B, 4);
        o.write(0, 0x28, 0xF0);
        let s = run(&mut o, 0, 53267);
        let n = rising_crossings(&s);
        assert!((438..=442).contains(&n), "{n} cycles in a second");
        let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!((250..=256).contains(&peak), "full level reaches the 9-bit top: {peak}");
    }

    #[test]
    fn tl_8_is_6_db_down() {
        let peak = |tl: u8| {
            let mut o = Opn::new();
            sine(&mut o, 4, 0x43B, 4);
            o.write(1, 0x4D, tl); // channel 5 (part 1, channel 2), slot S4
            o.write(0, 0x28, 0xF5);
            run(&mut o, 4, 2000).iter().map(|v| v.unsigned_abs()).max().unwrap() as f64
        };
        let ratio = peak(0) / peak(8);
        assert!((1.9..2.1).contains(&ratio), "{ratio}");
    }

    #[test]
    fn key_off_releases_to_silence() {
        let mut o = Opn::new();
        sine(&mut o, 1, 0x43B, 4);
        o.write(0, 0x28, 0xF1);
        run(&mut o, 1, 500);
        o.write(0, 0x28, 0x01);
        let s = run(&mut o, 1, 3000);
        assert!(s[..20].iter().any(|&v| v != 0), "the release is not instant at RR 15");
        assert!(s[2000..].iter().all(|&v| v == 0));
    }

    #[test]
    fn multiple_and_detune_move_the_pitch() {
        let mut o = Opn::new();
        sine(&mut o, 0, 0x43B, 4);
        o.write(0, 0x3C, 0x02); // S4: MUL 2
        o.write(0, 0x28, 0xF0);
        let n = rising_crossings(&run(&mut o, 0, 53267));
        assert!((878..=882).contains(&n), "{n}");
        // detune follows the key code: block 4 with F11 and N3 set is 19
        assert_eq!(key_code(0x6A0, 4), 19);
        assert_eq!(phase_increment(0x43B, 4, key_code(0x43B, 4), 1, 1), (0x43B << 4 >> 1) + DETUNE[1][key_code(0x43B, 4) as usize] as u32);
        assert_eq!(phase_increment(0x43B, 4, 17, 5, 0), ((0x43B << 4 >> 1) - DETUNE[1][17] as u32) >> 1, "DT 5 subtracts; MUL 0 halves");
    }

    #[test]
    fn channel_3_special_mode_gives_operators_their_own_pitch() {
        let mut o = Opn::new();
        sine(&mut o, 2, 0x43B, 4);
        // operator 4 stays on channel 3's frequency; make operator 1 the carrier instead
        o.write(0, 0x42, 0); // S1 full level
        o.write(0, 0x4E, 0x7F); // S4 silent
        o.write(0, 0xAD, 5 << 3 | 0x04); // A9h/ADh: operator 1, 0x43B block 5 = 880 Hz
        o.write(0, 0xA9, 0x3B);
        o.write(0, 0x28, 0xF2);
        let normal = rising_crossings(&run(&mut o, 2, 53267));
        assert!((438..=442).contains(&normal), "{normal}");
        o.set_ch3_special(true);
        let special = rising_crossings(&run(&mut o, 2, 53267));
        assert!((878..=882).contains(&special), "{special}");
    }

    #[test]
    fn lfo_am_swings_the_level() {
        let mut o = Opn::new();
        sine(&mut o, 0, 0x43B, 4);
        o.write(0, 0x6C, 0x80); // S4: AM on
        o.write(0, 0xB4, 0xF0); // AMS 3
        o.write(0, 0x22, 0x08 | 7); // LFO on, 72 Hz
        o.write(0, 0x28, 0xF0);
        let s = run(&mut o, 0, 53267 / 10);
        let peaks: Vec<u16> = s.chunks(121).map(|c| c.iter().map(|v| v.unsigned_abs()).max().unwrap()).collect();
        let (lo, hi) = (*peaks.iter().min().unwrap() as f64, *peaks.iter().max().unwrap() as f64);
        assert!(hi / lo > 3.0, "11.8 dB of swing: {lo}..{hi}");
    }

    #[test]
    fn envelope_rates() {
        assert_eq!(rate(0, 3, 31), 0, "rate 0 holds whatever the key scaling");
        assert_eq!(rate(31, 0, 31), 63);
        assert_eq!(rate(10, 1, 20), 20 + (20 >> 2));
        assert_eq!(eg_increment(63, 5), 8);
        assert_eq!(eg_increment(4, 1), 0, "slow rates step on multiples of 2^shift only");
        assert_eq!((0..8 << 10).map(|c| eg_increment(4, c)).sum::<u32>(), 4, "rate 4: shift 10, half the steps");
        assert_eq!(sustain_level(15), 0x3E0);
    }

    #[test]
    fn ssg_eg_repeats_and_holds() {
        // a fast decay with SSG-EG 8 (repeating saw) keeps sounding; 9 (decay once) goes quiet
        let level = |ssg: u8| {
            let mut o = Opn::new();
            sine(&mut o, 0, 0x43B, 4);
            o.write(0, 0x6C, 20); // S4: D1R 20
            o.write(0, 0x8C, 0xFF); // SL 15
            o.write(0, 0x9C, ssg);
            o.write(0, 0x28, 0xF0);
            let s = run(&mut o, 0, 40_000);
            s[30_000..].iter().map(|v| v.unsigned_abs()).max().unwrap()
        };
        assert!(level(0x08) > 100, "repeating");
        assert_eq!(level(0x09), 0, "decayed once, held quiet");
        assert!(level(0x0B) > 200, "decayed once, held loud");
    }

    #[test]
    fn self_contained() {
        let src = include_str!("mod.rs");
        let body = &src[..src.find("#[cfg(test)]").unwrap()];
        for bad in ["crate::", "super::", "std::"] {
            assert!(!body.contains(bad), "the OPN core uses {bad}");
        }
    }
}
