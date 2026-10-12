//! The Genesis around its CPUs: the 68000's memory map (Genesis Software Manual, "Memory map"),
//! the Z80's (its RAM, the bank register and the window onto the 68000's bus), the master clock,
//! the I/O registers, the bus arbitration between the two CPUs and VDP DMA. Implements the
//! 68000's [`Bus`] and the Z80's [`Z80Bus`].

use crate::cart::{Cart, Region};
use crate::cpu::m68k::Bus;
use crate::cpu::z80::Z80Bus;
use crate::eeprom::{self, Eeprom};
use crate::psg::{self, Psg};
use crate::vdp::Vdp;
use crate::ym2612::{self, Ym2612};

/// Master clocks (53.693175 MHz NTSC, 53.203424 MHz PAL) per 68000 clock.
pub const M68K_DIVIDER: u64 = 7;
/// Master clocks per Z80 clock.
pub const Z80_DIVIDER: u64 = 15;
/// Master clocks per scanline.
pub const LINE_CLOCKS: u64 = 3420;
/// Scanlines per frame.
pub const LINES_NTSC: u32 = 262;
pub const LINES_PAL: u32 = 313;
/// Master clocks without a TH falling edge after which a 6-button pad's counter starts again
/// (about 1.5 ms).
pub const TH_TIMEOUT: u64 = 80_000;

/// Where in a line (master clocks from its start) the active display ends: H-blank, the
/// H-interrupt.
pub const HBLANK_AT: u64 = 2650;

/// Everything but the CPUs.
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct System {
    pub cart: Cart,
    /// The cart's backup RAM (the header's "RA" declaration), one entry per byte it stores. It is
    /// the cart's, not the machine's: a state load keeps the one in the machine.
    #[cfg_attr(feature = "savestate", serde(skip))]
    pub sram: Vec<u8>,
    /// Written since the frontend last took it (see `Genesis::take_sram_dirty`).
    #[cfg_attr(feature = "savestate", serde(skip))]
    pub sram_dirty: bool,
    /// The backup RAM is on the bus in place of ROM: always when the ROM ends below it, else
    /// when $A130F1 bit 0 is set (Sega's mapper register for carts with more than 2 MB of ROM).
    pub sram_mapped: bool,
    /// $A130F1 bit 1: the backup RAM ignores writes.
    pub sram_protected: bool,
    /// Sega's bank mapper (carts over 4 MB, Super Street Fighter II): the 512 KB bank each of the
    /// eight 512 KB slots of $000000-$3FFFFF shows, written to $A130F3-$A130FF for slots 1-7
    /// (slot 0 stays bank 0).
    pub banks: [u8; 8],
    /// A serial EEPROM on the cart (its memory is `sram`), for the carts `eeprom::spec_for` knows.
    pub eeprom: Option<Eeprom>,
    /// 64 KB of 68000 work RAM at $FF0000 (mirrored from $E00000).
    pub ram: Vec<u8>,
    /// The Z80's 8 KB.
    pub zram: Vec<u8>,
    pub vdp: Vdp,
    /// The YM2612's ports, timers and status (its sound arrives at M4).
    pub ym: Ym2612,
    /// The PSG in the VDP, and master clocks it is owed toward its next tick.
    pub psg: Psg,
    psg_acc: u64,
    pub region: Region,
    /// Master clocks since power-on.
    pub clock: u64,
    /// The clock at the start of the current frame's line 0.
    pub frame_start: u64,
    /// The last word the 68000 read (the data bus keeps it: the VDP status register's bits
    /// 15-10 show it).
    pub open_bus: u16,
    /// The HV counter as latched when register 0 bit 1 was set (it reads this until cleared).
    pub hv_latch: Option<u16>,
    /// Z80 bus request (written to $A11100) and reset (written to $A11200, low = held).
    pub z80_busreq: bool,
    pub z80_reset: bool,
    /// The Z80 left reset since the last step: it restarts from 0.
    pub z80_reset_released: bool,
    /// The Z80's window onto the 68000's bus: address bits 23-15.
    pub z80_bank: u32,
    /// TMSS: the last long written to $A14000.
    pub tmss: u32,
    /// The pads' buttons, active-high (see `Genesis::set_buttons`).
    pub pads: [u16; 2],
    /// The I/O ports' control registers ($A10009, $A1000B, $A1000D) and data latches.
    pub io_ctrl: [u8; 3],
    pub io_data: [u8; 3],
    /// Ports 1 and 2 hold a 6-button pad (else a 3-button one).
    pub six_button: [bool; 2],
    /// A 6-button pad's TH counter (falling edges, 0-3) and the clock of its last falling edge.
    th_count: [u8; 2],
    th_edge: [u64; 2],
}

impl System {
    pub fn new(cart: Cart, region: Region) -> System {
        let eeprom = eeprom::spec_for(&cart.header.product).map(Eeprom::new);
        let sram = match cart.header.sram {
            _ if eeprom.is_some() => vec![0xFF; eeprom.as_ref().unwrap().spec.size],
            Some(d) if d.odd_only() || d.even_only() => vec![0xFF; ((d.end - (d.start & !1)) >> 1) as usize + 1],
            Some(d) => vec![0xFF; (d.end - d.start) as usize + 1],
            None => Vec::new(),
        };
        let mut s = System {
            sram,
            sram_dirty: false,
            sram_mapped: false,
            sram_protected: false,
            banks: [0, 1, 2, 3, 4, 5, 6, 7],
            eeprom,
            cart,
            ram: vec![0; 0x10000],
            zram: vec![0; 0x2000],
            vdp: Vdp::new(region.pal()),
            ym: Ym2612::new(),
            psg: Psg::new(),
            psg_acc: 0,
            region,
            clock: 0,
            frame_start: 0,
            open_bus: 0,
            hv_latch: None,
            z80_busreq: false,
            z80_reset: true,
            z80_reset_released: false,
            z80_bank: 0,
            tmss: 0,
            pads: [0; 2],
            io_ctrl: [0; 3],
            io_data: [0x7F; 3],
            six_button: [false; 2],
            th_count: [0; 2],
            th_edge: [0; 2],
        };
        s.reset_mapper();
        s
    }

    /// Runs the sound chips to the current clock: the YM2612's new samples, each with the PSG's
    /// output over the same span (its ticks averaged) added.
    pub fn sync_sound(&mut self) {
        self.ym.trim();
        let from = self.ym.out.len();
        self.ym.sync(self.clock);
        for s in &mut self.ym.out[from..] {
            self.psg_acc += ym2612::MASTER_PER_SAMPLE;
            let (mut sum, mut n) = (0, 0);
            while self.psg_acc >= psg::MASTER_PER_TICK {
                self.psg_acc -= psg::MASTER_PER_TICK;
                self.psg.tick();
                sum += self.psg.output();
                n += 1;
            }
            let p = if n > 0 { sum / n } else { self.psg.output() };
            s[0] = (s[0] as i32 + p).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            s[1] = (s[1] as i32 + p).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
    }

    fn ym_status(&mut self) -> u8 {
        self.sync_sound();
        self.ym.status(self.clock)
    }

    fn ym_write(&mut self, port: u8, v: u8) {
        self.sync_sound();
        self.ym.write(port, v, self.clock);
    }

    fn psg_write(&mut self, v: u8) {
        self.sync_sound();
        self.psg.write(v);
    }

    /// The cart's mapper register at reset: backup RAM on the bus only where no ROM is.
    pub fn reset_mapper(&mut self) {
        self.sram_mapped = self.cart.header.sram.is_some_and(|d| self.cart.rom.len() as u32 <= (d.start & !1));
        self.sram_protected = false;
        self.banks = [0, 1, 2, 3, 4, 5, 6, 7];
    }

    /// Whether the cart has Sega's bank mapper: more ROM than the 4 MB window.
    fn banked(&self) -> bool {
        self.cart.rom.len() > 0x40_0000
    }

    /// A bank register write ($A130F3 + 2 (n - 1) for slot n).
    fn bank_write(&mut self, addr: u32, v: u8) {
        if self.banked() {
            let slot = ((addr & 0xF) >> 1) as usize;
            if slot > 0 {
                self.banks[slot] = v & 0x3F;
            }
        }
    }

    /// The ROM offset a 68000 cart address reads, through the bank mapper.
    fn rom_offset(banks: &[u8; 8], banked: bool, addr: u32) -> usize {
        if banked { (banks[(addr >> 19 & 7) as usize] as usize) << 19 | (addr & 0x7_FFFF) as usize } else { addr as usize }
    }

    /// $A130F1, the mapper register: bit 0 puts the backup RAM on the bus, bit 1 protects it.
    fn mapper_write(&mut self, v: u8) {
        if self.cart.header.sram.is_some() {
            self.sram_mapped = v & 1 != 0;
            self.sram_protected = v & 2 != 0;
        }
    }

    /// The backup RAM entry at a 68000 byte address, when it is on the bus there.
    fn sram_index(&self, addr: u32) -> Option<usize> {
        let d = self.cart.header.sram?;
        if !self.sram_mapped || addr > d.end {
            return None;
        }
        let i = if d.odd_only() || d.even_only() {
            let base = if d.odd_only() { d.start | 1 } else { d.start & !1 };
            if addr < base || (addr ^ base) & 1 != 0 {
                return None;
            }
            (addr - base) >> 1
        } else {
            addr.checked_sub(d.start)?
        };
        ((i as usize) < self.sram.len()).then_some(i as usize)
    }

    fn sram_write(&mut self, i: usize, v: u8) {
        if !self.sram_protected && self.sram[i] != v {
            self.sram[i] = v;
            self.sram_dirty = true;
        }
    }

    /// A cart byte: backup RAM where it is mapped (open bus, $FF, on the half it does not
    /// drive), else ROM.
    fn cart8(&self, addr: u32) -> u8 {
        if let Some(e) = &self.eeprom
            && (addr == e.spec.sda_in.0 || addr == e.spec.scl.0 || addr == e.spec.sda_out.0)
        {
            return if addr == e.spec.sda_in.0 { (e.sda_line() as u8) << e.spec.sda_in.1 } else { 0 };
        }
        if self.sram_mapped
            && let Some(d) = self.cart.header.sram
            && addr >= d.start & !1
            && addr <= d.end
        {
            return self.sram_index(addr).map_or(0xFF, |i| self.sram[i]);
        }
        self.cart.rom.get(Self::rom_offset(&self.banks, self.banked(), addr)).copied().unwrap_or(0xFF)
    }

    fn cart16(&self, addr: u32) -> u16 {
        if (self.sram_mapped || self.eeprom.is_some()) && addr >= 0x20_0000 {
            (self.cart8(addr) as u16) << 8 | self.cart8(addr | 1) as u16
        } else {
            self.rom16(addr)
        }
    }

    pub fn lines(&self) -> u32 {
        if self.region.pal() { LINES_PAL } else { LINES_NTSC }
    }

    /// The version register ($A10001): overseas, PAL, no expansion unit, version 0 (no TMSS).
    fn version(&self) -> u8 {
        let mut v = 0x20;
        if self.region.overseas() {
            v |= 0x80;
        }
        if self.region.pal() {
            v |= 0x40;
        }
        v
    }

    /// TH as a port's lines carry it: the latch where the port drives it, else pulled high.
    fn th(&self, port: usize) -> bool {
        self.io_ctrl[port] & 0x40 == 0 || self.io_data[port] & 0x40 != 0
    }

    /// A 6-button pad's TH counter now: it falls back to 0 when TH has not fallen for about
    /// 1.5 ms (Sega's 6-button pad notes).
    fn th_count(&self, port: usize) -> u8 {
        if self.clock.saturating_sub(self.th_edge[port]) > TH_TIMEOUT { 0 } else { self.th_count[port] }
    }

    /// A pad port's data register. The 3-button pad answers by TH: high, C B RIGHT LEFT DOWN UP;
    /// low, START A 0 0 DOWN UP. The 6-button pad counts TH's falling edges: after the second,
    /// TH low reads START A 0 0 0 0 (how a game knows it) and TH high C B MODE X Y Z; after the
    /// third, TH low reads START A 1 1 1 1; the fourth starts again. Lines the port drives as
    /// outputs read back the latch.
    fn pad_read(&self, port: usize) -> u8 {
        let latch = self.io_data[port];
        let out = self.io_ctrl[port] & 0x7F;
        let th = self.th(port);
        let b = if port < 2 { self.pads[port] } else { 0 };
        let count = if port < 2 && self.six_button[port] { self.th_count(port) } else { 0 };
        // active low (held reads 0)
        let held = match (th, count) {
            (true, 2) => (b >> 8 & 0x0F) | (b & 0x30),
            (true, _) => b & 0x3F,
            (false, 2) => (b >> 2 & 0x30) | 0x0F,
            (false, 3) => b >> 2 & 0x30,
            (false, _) => (b & 0x03) | 0x0C | (b >> 2) & 0x30,
        };
        let input = (!held as u8 & 0x3F) | if th { 0x40 } else { 0 };
        (latch & out) | (input & !out)
    }

    fn io_read(&mut self, addr: u32) -> u8 {
        match addr & 0x1F {
            0x00 | 0x01 => self.version(),
            0x02 | 0x03 => self.pad_read(0),
            0x04 | 0x05 => self.pad_read(1),
            0x06 | 0x07 => self.pad_read(2),
            0x08 | 0x09 => self.io_ctrl[0],
            0x0A | 0x0B => self.io_ctrl[1],
            0x0C | 0x0D => self.io_ctrl[2],
            _ => 0,
        }
    }

    fn io_write(&mut self, addr: u32, v: u8) {
        let port = match addr & 0x1F {
            0x02..=0x05 => Some((addr as usize & 0x1F) / 2 - 1),
            0x08..=0x0B => Some((addr as usize & 0x1F) / 2 - 4),
            _ => None,
        };
        let before = port.map(|p| self.th(p));
        self.io_latch(addr, v);
        if let (Some(p), Some(true)) = (port, before)
            && !self.th(p)
        {
            self.th_count[p] = (self.th_count(p) + 1) & 3;
            self.th_edge[p] = self.clock;
        }
    }

    fn io_latch(&mut self, addr: u32, v: u8) {
        match addr & 0x1F {
            0x02 | 0x03 => self.io_data[0] = v,
            0x04 | 0x05 => self.io_data[1] = v,
            0x06 | 0x07 => self.io_data[2] = v,
            0x08 | 0x09 => self.io_ctrl[0] = v,
            0x0A | 0x0B => self.io_ctrl[1] = v,
            0x0C | 0x0D => self.io_ctrl[2] = v,
            _ => {}
        }
    }

    /// Whether the Z80 runs: not held in reset, its bus not taken by the 68000.
    pub fn z80_running(&self) -> bool {
        !self.z80_reset && !self.z80_busreq
    }

    /// Whether the 68000 may touch the Z80's side (BUSREQ granted, or the Z80 held in reset).
    fn z80_bus_held(&self) -> bool {
        self.z80_busreq || self.z80_reset
    }

    fn set_z80_reset(&mut self, held: bool) {
        if self.z80_reset && !held {
            self.z80_reset_released = true;
        }
        self.z80_reset = held;
    }

    fn rom16(&self, addr: u32) -> u16 {
        let a = Self::rom_offset(&self.banks, self.banked(), addr);
        let rom = &self.cart.rom;
        if a + 1 < rom.len() { (rom[a] as u16) << 8 | rom[a + 1] as u16 } else { 0xFFFF }
    }

    pub fn read16(&mut self, addr: u32) -> u16 {
        match addr {
            0x00_0000..=0x3F_FFFF => self.cart16(addr),
            0xA0_0000..=0xA0_FFFF => {
                let b = self.read8(addr) as u16;
                b << 8 | b
            }
            0xA1_0000..=0xA1_001F => {
                let b = self.io_read(addr) as u16;
                b << 8 | b
            }
            // bit 8: 0 = the 68000 has the Z80's bus
            0xA1_1100..=0xA1_1101 => {
                if self.z80_busreq && !self.z80_reset {
                    0
                } else {
                    0x0100
                }
            }
            0xC0_0000..=0xC0_001F => self.vdp_read(addr),
            0xE0_0000..=0xFF_FFFF => {
                let a = (addr & 0xFFFF) as usize;
                (self.ram[a] as u16) << 8 | self.ram[a + 1] as u16
            }
            _ => 0xFFFF,
        }
    }

    pub fn read8(&mut self, addr: u32) -> u8 {
        match addr {
            0x00_0000..=0x3F_FFFF => self.cart8(addr),
            0xA0_0000..=0xA0_FFFF => {
                if !self.z80_bus_held() {
                    return 0xFF;
                }
                match addr & 0xFFFF {
                    a @ 0x0000..=0x3FFF => self.zram[(a & 0x1FFF) as usize],
                    // the YM2612's status, at each of its four ports and their mirrors
                    0x4000..=0x5FFF => self.ym_status(),
                    _ => 0xFF,
                }
            }
            0xA1_0000..=0xA1_001F => self.io_read(addr),
            0xA1_1100 => {
                if self.z80_busreq && !self.z80_reset {
                    0
                } else {
                    1
                }
            }
            0xC0_0000..=0xC0_001F => {
                let w = self.vdp_read(addr & !1);
                if addr & 1 == 0 { (w >> 8) as u8 } else { w as u8 }
            }
            0xE0_0000..=0xFF_FFFF => self.ram[(addr & 0xFFFF) as usize],
            _ => 0xFF,
        }
    }

    fn write16(&mut self, addr: u32, v: u16) {
        match addr {
            0x20_0000..=0x3F_FFFF => {
                self.write8(addr, (v >> 8) as u8);
                self.write8(addr | 1, v as u8);
            }
            0xA1_30F0 => self.mapper_write(v as u8),
            0xA1_30F2..=0xA1_30FE => self.bank_write(addr | 1, v as u8),
            0xA0_0000..=0xA0_FFFF => self.write8(addr, (v >> 8) as u8),
            0xA1_0000..=0xA1_001F => self.io_write(addr, v as u8),
            0xA1_1100 => self.z80_busreq = v & 0x0100 != 0,
            0xA1_1200 => self.set_z80_reset(v & 0x0100 == 0),
            0xA1_4000 => self.tmss = (self.tmss & 0xFFFF) | (v as u32) << 16,
            0xA1_4002 => self.tmss = (self.tmss & 0xFFFF_0000) | v as u32,
            0xC0_0000..=0xC0_001F => self.vdp_write(addr, v),
            0xE0_0000..=0xFF_FFFF => {
                let a = (addr & 0xFFFF) as usize;
                self.ram[a] = (v >> 8) as u8;
                self.ram[a + 1] = v as u8;
            }
            _ => {}
        }
    }

    fn write8(&mut self, addr: u32, v: u8) {
        match addr {
            0x20_0000..=0x3F_FFFF => {
                if let Some(e) = &mut self.eeprom
                    && (addr == e.spec.scl.0 || addr == e.spec.sda_out.0)
                {
                    let (mut scl, mut sda) = e.lines();
                    if addr == e.spec.scl.0 {
                        scl = v >> e.spec.scl.1 & 1 != 0;
                    }
                    if addr == e.spec.sda_out.0 {
                        sda = v >> e.spec.sda_out.1 & 1 != 0;
                    }
                    if e.set_lines(scl, sda, &mut self.sram) {
                        self.sram_dirty = true;
                    }
                } else if let Some(i) = self.sram_index(addr) {
                    self.sram_write(i, v);
                }
            }
            0xA1_30F1 => self.mapper_write(v),
            0xA1_30F3..=0xA1_30FF if addr & 1 != 0 => self.bank_write(addr, v),
            0xA0_0000..=0xA0_FFFF => {
                if self.z80_bus_held() {
                    match addr & 0xFFFF {
                        a @ 0x0000..=0x3FFF => self.zram[(a & 0x1FFF) as usize] = v,
                        a @ 0x4000..=0x5FFF => self.ym_write(a as u8 & 3, v),
                        _ => {}
                    }
                }
            }
            0xA1_0000..=0xA1_001F => self.io_write(addr, v),
            0xA1_1100 => self.z80_busreq = v & 1 != 0,
            0xA1_1200 => self.set_z80_reset(v & 1 == 0),
            // a byte write to the VDP puts the byte on both halves of the bus
            0xC0_0000..=0xC0_001F => self.vdp_write(addr & !1, (v as u16) << 8 | v as u16),
            0xE0_0000..=0xFF_FFFF => self.ram[(addr & 0xFFFF) as usize] = v,
            _ => {}
        }
    }

    fn vdp_read(&mut self, addr: u32) -> u16 {
        match addr & 0x1E {
            0x00 | 0x02 => {
                let (v, done) = self.vdp.read_data(self.clock);
                self.clock = self.clock.max(done);
                v
            }
            0x04 | 0x06 => {
                self.update_blank_flags();
                self.vdp.status(self.clock, self.open_bus)
            }
            0x08..=0x0E => self.hv_latch.unwrap_or_else(|| self.hv_counter()),
            _ => 0xFFFF,
        }
    }

    fn vdp_write(&mut self, addr: u32, v: u16) {
        match addr & 0x1E {
            0x00 | 0x02 => {
                let done = self.vdp.write_data(v, self.clock);
                self.clock = self.clock.max(done);
            }
            0x04 | 0x06 => {
                self.vdp.run(self.clock);
                self.vdp.write_control(v);
                if self.vdp.bus_dma_pending() {
                    self.run_bus_dma();
                }
                // register 0 bit 1 freezes the HV counter at the value it had when set
                match (self.vdp.reg[0] & 0x02 != 0, self.hv_latch) {
                    (true, None) => self.hv_latch = Some(self.hv_counter()),
                    (false, Some(_)) => self.hv_latch = None,
                    _ => {}
                }
            }
            // the PSG takes the low byte
            0x10..=0x16 => self.psg_write(v as u8),
            _ => {}
        }
    }

    /// A 68000-to-VDP DMA: the 68000 is held off the bus until the VDP has taken the last word
    /// into its FIFO (the slots pace it: MacDonald's rates, 18 bytes a line in active display
    /// and 205 in blanking in H40, 16 and 167 in H32).
    fn run_bus_dma(&mut self) {
        let (cart, ram, banks, banked) = (&self.cart, &self.ram, &self.banks, self.banked());
        let read = |a: u32| -> u16 {
            match a {
                0x00_0000..=0x3F_FFFF => {
                    let a = Self::rom_offset(banks, banked, a);
                    if a + 1 < cart.rom.len() { (cart.rom[a] as u16) << 8 | cart.rom[a + 1] as u16 } else { 0xFFFF }
                }
                0xE0_0000..=0xFF_FFFF => {
                    let a = (a & 0xFFFF) as usize;
                    (ram[a] as u16) << 8 | ram[a + 1] as u16
                }
                _ => 0xFFFF,
            }
        };
        let done = self.vdp.run_bus_dma(self.clock, read);
        self.clock = self.clock.max(done);
    }

    /// Runs the VDP's access slots up to the current clock (before it draws a line).
    pub fn vdp_sync(&mut self) {
        self.vdp.run(self.clock);
    }

    /// The scanline (0 = the first active line) and the master clock within it.
    pub fn line_position(&self) -> (u32, u64) {
        let t = self.clock.saturating_sub(self.frame_start);
        ((t / LINE_CLOCKS) as u32, t % LINE_CLOCKS)
    }

    fn update_blank_flags(&mut self) {
        let (line, x) = self.line_position();
        self.vdp.vblank = line >= self.vdp.active_lines() && line < self.lines() - 1 || line >= self.lines();
        self.vdp.hblank = x >= HBLANK_AT;
    }

    /// The HV counter ($C00008): V in the high byte, H in the low (MacDonald's counter ranges:
    /// H40 counts 00-B6 then E4-FF, H32 00-93 then E9-FF; V jumps back after EA (NTSC), 102
    /// (PAL) or 10A (PAL V30)).
    pub fn hv_counter(&self) -> u16 {
        let (line, x) = self.line_position();
        let h = if self.vdp.h40() {
            let v = (x * 210 / LINE_CLOCKS) as u16;
            if v <= 0xB6 { v } else { v - 0xB7 + 0xE4 }
        } else {
            let v = (x * 171 / LINE_CLOCKS) as u16;
            if v <= 0x93 { v } else { v - 0x94 + 0xE9 }
        };
        let line = line as u16;
        let v = if !self.region.pal() {
            if line <= 0xEA { line } else { line - 0xEB + 0xE5 }
        } else if self.vdp.v30() {
            if line <= 0x10A { line } else { line - 0x10B + 0x1D2 }
        } else if line <= 0x102 {
            line
        } else {
            line - 0x103 + 0x1CA
        };
        let v = if self.vdp.interlace2() { (v << 1) & 0xFE | (v >> 7) & 1 } else { v & 0xFF };
        v << 8 | h
    }

    /// A byte of the Z80's window onto the 68000's bus.
    fn z80_bank_read(&mut self, addr: u16) -> u8 {
        let a = self.z80_bank << 15 | (addr as u32 & 0x7FFF);
        match a {
            // the Z80 cannot reach the VDP through the window without locking up; treat as open
            0xC0_0000..=0xDF_FFFF => 0xFF,
            _ => self.read8(a),
        }
    }
}

impl Bus for System {
    #[inline]
    fn read_word(&mut self, addr: u32) -> u16 {
        self.clock += 4 * M68K_DIVIDER;
        let v = self.read16(addr);
        self.open_bus = v;
        v
    }

    #[inline]
    fn read_byte(&mut self, addr: u32) -> u8 {
        self.clock += 4 * M68K_DIVIDER;
        self.read8(addr)
    }

    #[inline]
    fn write_word(&mut self, addr: u32, value: u16) {
        self.clock += 4 * M68K_DIVIDER;
        self.write16(addr, value)
    }

    #[inline]
    fn write_byte(&mut self, addr: u32, value: u8) {
        self.clock += 4 * M68K_DIVIDER;
        self.write8(addr, value)
    }

    #[inline]
    fn idle(&mut self, clocks: u32) {
        self.clock += clocks as u64 * M68K_DIVIDER;
    }

    fn interrupt_ack(&mut self, level: u8) -> Option<u8> {
        // the auto-vector (VPA) cycle
        self.clock += 4 * M68K_DIVIDER;
        if level == 6 {
            self.vdp.vint_pending = false;
        } else if level == 4 {
            self.vdp.hint_pending = false;
        }
        None
    }

    fn tas_writes(&self) -> bool {
        false
    }
}

/// The Z80's side: 8 KB RAM at 0000h (mirrored to 3FFFh), the YM2612 at 4000h, the bank
/// register at 6000h (written a bit at a time, LSB first), the VDP/PSG at 7F00h, and the 32 KB
/// window onto the 68000's bus at 8000h.
impl Z80Bus for System {
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x3FFF => self.zram[(addr & 0x1FFF) as usize],
            0x4000..=0x5FFF => self.ym_status(),
            0x8000..=0xFFFF => self.z80_bank_read(addr),
            _ => 0xFF,
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x0000..=0x3FFF => self.zram[(addr & 0x1FFF) as usize] = val,
            0x4000..=0x5FFF => self.ym_write(addr as u8 & 3, val),
            0x6000..=0x60FF => self.z80_bank = (self.z80_bank >> 1 | (val as u32 & 1) << 8) & 0x1FF,
            0x7F11 | 0x7F13 | 0x7F15 | 0x7F17 => self.psg_write(val),
            0x8000..=0xFFFF => {
                let a = self.z80_bank << 15 | (addr as u32 & 0x7FFF);
                if !(0xC0_0000..=0xDF_FFFF).contains(&a) {
                    self.write8(a, val);
                }
            }
            _ => {}
        }
    }

    fn port_in(&mut self, _port: u16) -> u8 {
        0xFF
    }

    fn port_out(&mut self, _port: u16, _val: u8) {}

    fn tick(&mut self, _t: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::rom_with;

    fn system(mut rom: Vec<u8>, size: usize) -> System {
        rom.resize(size, 0x5A);
        System::new(Cart::load(&rom).unwrap(), Region::Americas)
    }

    #[test]
    fn odd_byte_sram_below_the_rom_end_is_always_mapped() {
        let mut s = system(rom_with(b"U", Some((0xF8, 0x20_0001, 0x20_3FFF))), 0x10_0000);
        assert_eq!(s.sram.len(), 0x2000);
        assert!(s.sram_mapped);
        s.write8(0x20_0001, 0x12);
        s.write8(0x20_0000, 0x34); // the even half is not connected
        s.write16(0x20_0002, 0xAB56);
        assert_eq!(&s.sram[..2], &[0x12, 0x56]);
        assert_eq!(s.read8(0x20_0001), 0x12);
        assert_eq!(s.read16(0x20_0000), 0xFF12);
        assert_eq!(s.read16(0x20_0002), 0xFF56);
        assert!(s.sram_dirty);
    }

    #[test]
    fn sram_over_rom_needs_the_mapper_register() {
        // 3 MB of ROM with backup RAM at $200001 (Phantasy Star IV's layout)
        let mut s = system(rom_with(b"U", Some((0xF8, 0x20_0001, 0x20_3FFF))), 0x30_0000);
        assert!(!s.sram_mapped, "ROM at reset");
        assert_eq!(s.read8(0x20_0001), 0x5A);
        s.write8(0x20_0001, 0x77);
        s.write8(0xA1_30F1, 1);
        assert_eq!(s.read8(0x20_0001), 0xFF, "the write went nowhere");
        s.write8(0x20_0001, 0x77);
        assert_eq!(s.read8(0x20_0001), 0x77);
        s.write8(0xA1_30F1, 3); // protected
        s.write8(0x20_0001, 0x99);
        assert_eq!(s.read8(0x20_0001), 0x77);
        s.write16(0xA1_30F0, 0);
        assert_eq!(s.read8(0x20_0001), 0x5A, "ROM again");
        assert_eq!(s.read8(0x28_0000), 0x5A, "ROM above the backup RAM is never covered");
        s.reset_mapper();
        assert!(!s.sram_mapped);
    }

    #[test]
    fn word_wide_sram() {
        let mut s = system(rom_with(b"U", Some((0xE0, 0x20_0000, 0x20_FFFF))), 0x8_0000);
        assert_eq!(s.sram.len(), 0x1_0000);
        s.write16(0x20_0010, 0xBEEF);
        assert_eq!(s.read16(0x20_0010), 0xBEEF);
        assert_eq!(&s.sram[0x10..0x12], &[0xBE, 0xEF]);
    }

    #[test]
    fn the_bank_mapper_pages_512_kb_slots() {
        let mut rom = rom_with(b"U", None);
        rom.resize(0x50_0000, 0);
        for bank in 0..10u32 {
            rom[(bank << 19) as usize + 0x400] = bank as u8 + 0x10;
        }
        let mut s = System::new(Cart::load(&rom).unwrap(), Region::Americas);
        assert_eq!(s.read8(0x38_0400), 0x17, "identity at reset");
        s.write8(0xA1_30FF, 9);
        assert_eq!(s.read8(0x38_0400), 0x19);
        s.write16(0xA1_30FC, 8);
        assert_eq!(s.read16(0x30_0400), 0x1800);
        s.write8(0xA1_30F1, 1); // the backup RAM register is not a bank register
        assert_eq!(s.read8(0x00_0400), 0x10);
        s.reset_mapper();
        assert_eq!(s.read8(0x38_0400), 0x17);
    }

    /// Writes TH for port 1 (as an output) and reads the port.
    fn th_read(s: &mut System, th: bool) -> u8 {
        s.write8(0xA1_0003, if th { 0x40 } else { 0 });
        s.read8(0xA1_0003) & 0x3F
    }

    #[test]
    fn the_six_button_pad_answers_its_th_sequence() {
        let mut s = system(rom_with(b"U", None), 0x8_0000);
        s.write8(0xA1_0009, 0x40); // TH an output
        s.pads[0] = 1 << 8 | 1 << 11 | 1 << 6; // Z, MODE, A
        // a 3-button pad never shows the extra buttons
        for _ in 0..4 {
            assert_eq!(th_read(&mut s, true), 0x3F);
            assert_eq!(th_read(&mut s, false), 0x3F & !0x10 & !0x0C, "A held; bits 2-3 low");
        }
        s.six_button[0] = true;
        s.clock += TH_TIMEOUT + 1;
        let seq: Vec<u8> = (0..4).flat_map(|_| [th_read(&mut s, true), th_read(&mut s, false)]).collect();
        assert_eq!(
            seq,
            vec![0x3F, 0x23, 0x3F, 0x20, 0x36, 0x2F, 0x3F, 0x23],
            "normal, normal, the 0000 marker, then MODE X Y Z (Z, MODE held), 1111, normal again"
        );
        // the counter times out
        s.clock += TH_TIMEOUT + 1;
        assert_eq!((th_read(&mut s, true), th_read(&mut s, false)), (0x3F, 0x23));
    }

    #[test]
    fn no_sram_no_mapper() {
        let mut s = system(rom_with(b"U", None), 0x40_0000);
        s.write8(0xA1_30F1, 1);
        assert!(!s.sram_mapped);
        assert_eq!(s.read8(0x20_0001), 0x5A);
    }
}
