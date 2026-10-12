//! Plum's Genesis / Mega Drive core: the 68000 (`cpu::m68k`), the cartridge (`cart`), the VDP
//! (`vdp`) and the rest of the system (`system`). No dependencies by default; the `savestate`
//! feature adds serde + bincode.

pub mod cart;
pub mod cpu;
pub mod system;
pub mod vdp;

use cart::{Cart, Region};
use cpu::m68k::M68k;
use system::{LINE_CLOCKS, LINES_NTSC, LINES_PAL, System};

/// A Genesis with a cartridge in.
pub struct Genesis {
    pub cpu: M68k,
    pub sys: System,
    /// Frames run since power-on.
    pub frame: u64,
}

impl Genesis {
    /// Powers on with `cart`, running as `region` (`None`: the region the header prefers).
    pub fn new(cart: Cart, region: Option<Region>) -> Genesis {
        let region = region.unwrap_or(cart.header.regions.preferred());
        let mut g = Genesis { cpu: M68k::new(), sys: System::new(cart, region), frame: 0 };
        g.reset();
        g
    }

    /// The reset button (and power-on): the 68000 reads its vectors.
    pub fn reset(&mut self) {
        self.cpu.reset(&mut self.sys);
    }

    /// Lines in a frame.
    pub fn lines(&self) -> u32 {
        if self.sys.region.pal() { LINES_PAL } else { LINES_NTSC }
    }

    /// Runs one frame: every scanline from the top of the active display to the end of V-blank.
    pub fn run_frame(&mut self) {
        let lines = self.lines();
        self.sys.vdp.latch_mode();
        let active = self.sys.vdp.frame_h as u32;
        for line in 0..lines {
            if line == 0 {
                self.sys.vdp.vblank = false;
            }
            if line == active {
                self.sys.vdp.vblank = true;
                self.sys.vdp.vint_pending = true;
            }
            let end = self.sys.clock - self.sys.clock % LINE_CLOCKS + LINE_CLOCKS;
            while self.sys.clock < end {
                self.cpu.ipl = self.interrupt_level();
                self.cpu.step(&mut self.sys);
            }
            if line < active {
                self.sys.vdp.render_line(line as usize);
            }
        }
        self.frame += 1;
    }

    /// The 68000's interrupt input: V-int (6) when pending and enabled.
    fn interrupt_level(&self) -> u8 {
        let v = &self.sys.vdp;
        if v.vint_pending && v.vint_enabled() { 6 } else { 0 }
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

    /// Pad `port`'s buttons, active-high: UP DOWN LEFT RIGHT B C A START (bits 0-7), then
    /// Z Y X MODE (bits 8-11).
    pub fn set_buttons(&mut self, port: usize, mask: u16) {
        if port < 2 {
            self.sys.pads[port] = mask;
        }
    }
}
