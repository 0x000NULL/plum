//! The Genesis as the 68000 sees it: the memory map (Genesis Software Manual, "Memory map"), the
//! master clock and the I/O registers. Implements the 68000's [`Bus`].

use crate::cart::{Cart, Region};
use crate::cpu::m68k::Bus;
use crate::vdp::Vdp;

/// Master clock (53.693175 MHz NTSC, 53.203424 MHz PAL) per 68000 clock.
pub const M68K_DIVIDER: u64 = 7;
/// Master clocks per scanline.
pub const LINE_CLOCKS: u64 = 3420;
/// Scanlines per frame.
pub const LINES_NTSC: u32 = 262;
pub const LINES_PAL: u32 = 313;

/// Everything but the 68000.
pub struct System {
    pub cart: Cart,
    /// 64 KB of 68000 work RAM at $FF0000 (mirrored from $E00000).
    pub ram: Vec<u8>,
    /// The Z80's 8 KB.
    pub zram: Vec<u8>,
    pub vdp: Vdp,
    pub region: Region,
    /// Master clocks since power-on.
    pub clock: u64,
    /// Z80 bus request (written to $A11100) and reset (written to $A11200, low = held).
    pub z80_busreq: bool,
    pub z80_reset: bool,
    /// TMSS: the last long written to $A14000.
    pub tmss: u32,
    /// The pads' buttons, active-high (see `Genesis::set_buttons`).
    pub pads: [u16; 2],
    /// The I/O ports' control registers ($A10009, $A1000B, $A1000D) and data latches.
    pub io_ctrl: [u8; 3],
    pub io_data: [u8; 3],
}

impl System {
    pub fn new(cart: Cart, region: Region) -> System {
        System {
            cart,
            ram: vec![0; 0x10000],
            zram: vec![0; 0x2000],
            vdp: Vdp::new(region.pal()),
            region,
            clock: 0,
            z80_busreq: false,
            z80_reset: true,
            tmss: 0,
            pads: [0; 2],
            io_ctrl: [0; 3],
            io_data: [0x7F; 3],
        }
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

    /// A pad port's data register (3-button protocol; the 6-button TH counter lands at M5).
    /// Lines the port drives as outputs read back the latch.
    fn pad_read(&self, port: usize) -> u8 {
        let latch = self.io_data[port];
        let out = self.io_ctrl[port] & 0x7F;
        let th = if out & 0x40 != 0 { latch & 0x40 != 0 } else { true };
        let b = if port < 2 { self.pads[port] } else { 0 };
        // active low; TH high: C B RIGHT LEFT DOWN UP, TH low: START A 0 0 DOWN UP
        let held = if th { b & 0x3F } else { (b & 0x03) | 0x0C | (b >> 2) & 0x30 };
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

    /// Whether the 68000 holds the Z80's bus (BUSREQ granted, or the Z80 held in reset).
    fn z80_bus_held(&self) -> bool {
        self.z80_busreq || self.z80_reset
    }

    fn read16(&mut self, addr: u32) -> u16 {
        match addr {
            0x00_0000..=0x3F_FFFF => {
                let a = addr as usize;
                let rom = &self.cart.rom;
                if a + 1 < rom.len() { (rom[a] as u16) << 8 | rom[a + 1] as u16 } else { 0xFFFF }
            }
            0xA0_0000..=0xA0_FFFF => {
                let b = self.read8(addr) as u16;
                b << 8 | b
            }
            0xA1_0000..=0xA1_001F => {
                let b = self.io_read(addr) as u16;
                b << 8 | b
            }
            0xA1_1100..=0xA1_1101 => {
                // bit 8: 0 = the 68000 has the Z80's bus
                if self.z80_busreq && !self.z80_reset { 0 } else { 0x0100 }
            }
            0xC0_0000..=0xC0_001F => self.vdp_read(addr),
            0xE0_0000..=0xFF_FFFF => {
                let a = (addr & 0xFFFF) as usize;
                (self.ram[a] as u16) << 8 | self.ram[a + 1] as u16
            }
            _ => 0xFFFF,
        }
    }

    fn read8(&mut self, addr: u32) -> u8 {
        match addr {
            0x00_0000..=0x3F_FFFF => self.cart.rom.get(addr as usize).copied().unwrap_or(0xFF),
            0xA0_0000..=0xA0_FFFF => {
                if !self.z80_bus_held() {
                    return 0xFF;
                }
                match addr & 0xFFFF {
                    a @ 0x0000..=0x3FFF => self.zram[(a & 0x1FFF) as usize],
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
            0xA0_0000..=0xA0_FFFF => self.write8(addr, (v >> 8) as u8),
            0xA1_0000..=0xA1_001F => self.io_write(addr, v as u8),
            0xA1_1100 => self.z80_busreq = v & 0x0100 != 0,
            0xA1_1200 => self.z80_reset = v & 0x0100 == 0,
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
            0xA0_0000..=0xA0_FFFF => {
                if self.z80_bus_held()
                    && let a @ 0x0000..=0x3FFF = addr & 0xFFFF
                {
                    self.zram[(a & 0x1FFF) as usize] = v;
                }
            }
            0xA1_0000..=0xA1_001F => self.io_write(addr, v),
            0xA1_1100 => self.z80_busreq = v & 1 != 0,
            0xA1_1200 => self.z80_reset = v & 1 == 0,
            // a byte write to the VDP puts the byte on both halves of the bus
            0xC0_0000..=0xC0_001F => self.vdp_write(addr & !1, (v as u16) << 8 | v as u16),
            0xE0_0000..=0xFF_FFFF => self.ram[(addr & 0xFFFF) as usize] = v,
            _ => {}
        }
    }

    fn vdp_read(&mut self, addr: u32) -> u16 {
        match addr & 0x1E {
            0x00 | 0x02 => self.vdp.read_data(),
            0x04 | 0x06 => self.vdp.status(),
            0x08..=0x0E => self.hv_counter(),
            _ => 0xFFFF,
        }
    }

    fn vdp_write(&mut self, addr: u32, v: u16) {
        match addr & 0x1E {
            0x00 | 0x02 => self.vdp.write_data(v),
            0x04 | 0x06 => self.vdp.write_control(v),
            // $C00011 (PSG) lands at M4
            _ => {}
        }
    }

    /// The scanline and the master clock within it.
    pub fn line_position(&self) -> (u32, u64) {
        let lines = if self.region.pal() { LINES_PAL } else { LINES_NTSC } as u64;
        let line = (self.clock / LINE_CLOCKS) % lines;
        (line as u32, self.clock % LINE_CLOCKS)
    }

    /// The HV counter ($C00008): V in the high byte, H in the low (M2 makes it exact).
    fn hv_counter(&self) -> u16 {
        let (line, x) = self.line_position();
        let h = (x * 256 / LINE_CLOCKS) as u16;
        let v = (line & 0xFF) as u16;
        v << 8 | h
    }
}

impl Bus for System {
    #[inline]
    fn read_word(&mut self, addr: u32) -> u16 {
        self.clock += 4 * M68K_DIVIDER;
        self.read16(addr)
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
