//! The VDP (315-5313), from Charles MacDonald's Sega Genesis VDP documentation and the Genesis
//! Software Manual: the ports, the 2-word command latch, VRAM/CRAM/VSRAM and the registers.
//! Rendering and DMA arrive at M2.

/// The frame buffer's largest size (H40, 240 lines).
pub const MAX_W: usize = 320;
pub const MAX_H: usize = 240;

#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Vdp {
    pub vram: Vec<u8>,
    /// 64 colours, 9-bit (----bbb-ggg-rrr-).
    pub cram: Vec<u16>,
    /// 40 vertical scroll words (and the 80-byte table's unused tail).
    pub vsram: Vec<u16>,
    pub reg: [u8; 24],
    /// The command latch: the first word written, waiting for the second.
    pending: Option<u16>,
    /// The access code (CD5-CD0) and address the data port uses.
    pub code: u8,
    pub addr: u16,
    /// The picture the last frame drew: RGBA8 (0xAABBGGRR in memory order R, G, B, A).
    #[cfg_attr(feature = "savestate", serde(skip, default = "blank_frame"))]
    pub frame: Vec<u32>,
    pub frame_w: usize,
    pub frame_h: usize,
    /// V-interrupt pending (status bit 7, F).
    pub vint_pending: bool,
    /// H-interrupt pending.
    pub hint_pending: bool,
    /// In V-blank (status bit 3).
    pub vblank: bool,
    pub pal: bool,
}

#[cfg(feature = "savestate")]
fn blank_frame() -> Vec<u32> {
    vec![0xFF00_0000; MAX_W * MAX_H]
}

impl Default for Vdp {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Vdp {
    pub fn new(pal: bool) -> Vdp {
        Vdp {
            vram: vec![0; 0x10000],
            cram: vec![0; 64],
            vsram: vec![0; 40],
            reg: [0; 24],
            pending: None,
            code: 0,
            addr: 0,
            frame: vec![0xFF00_0000; MAX_W * MAX_H],
            frame_w: 320,
            frame_h: 224,
            vint_pending: false,
            hint_pending: false,
            vblank: false,
            pal,
        }
    }

    /// H40 (320 pixels wide).
    pub fn h40(&self) -> bool {
        self.reg[12] & 0x81 != 0
    }

    /// V30 (240 lines; PAL only).
    pub fn v30(&self) -> bool {
        self.reg[1] & 0x08 != 0
    }

    /// The display is enabled (register 1 bit 6).
    pub fn display_on(&self) -> bool {
        self.reg[1] & 0x40 != 0
    }

    /// V-interrupts enabled (register 1 bit 5).
    pub fn vint_enabled(&self) -> bool {
        self.reg[1] & 0x20 != 0
    }

    /// The status register.
    pub fn status(&mut self) -> u16 {
        // FIFO empty (bit 9), the V-int flag, V-blank, PAL
        let mut s = 0x3400 | 0x0200;
        if self.vint_pending {
            s |= 0x80;
        }
        if self.vblank || !self.display_on() {
            s |= 0x08;
        }
        if self.pal {
            s |= 0x01;
        }
        self.pending = None;
        s
    }

    /// A word written to the control port.
    pub fn write_control(&mut self, v: u16) {
        if let Some(first) = self.pending.take() {
            self.code = (self.code & 0x03) | ((v >> 2) & 0x3C) as u8;
            self.addr = (first & 0x3FFF) | (v & 3) << 14;
            return;
        }
        if v & 0xC000 == 0x8000 {
            let r = ((v >> 8) & 0x1F) as usize;
            if r < 24 {
                self.reg[r] = v as u8;
            }
            return;
        }
        self.pending = Some(v);
        self.code = (self.code & 0x3C) | (v >> 14) as u8;
        self.addr = (self.addr & 0xC000) | (v & 0x3FFF);
    }

    /// A word written to the data port.
    pub fn write_data(&mut self, v: u16) {
        self.pending = None;
        match self.code & 0x0F {
            1 => {
                let a = self.addr as usize;
                // VRAM is byte-addressed; an odd address swaps the bytes
                let (hi, lo) = if a & 1 == 0 { ((v >> 8) as u8, v as u8) } else { (v as u8, (v >> 8) as u8) };
                self.vram[a & 0xFFFE] = hi;
                self.vram[(a & 0xFFFE) | 1] = lo;
            }
            3 => self.cram[(self.addr as usize >> 1) & 63] = v & 0x0EEE,
            5 => {
                let i = (self.addr as usize >> 1) & 63;
                if i < 40 {
                    self.vsram[i] = v & 0x07FF;
                }
            }
            _ => {}
        }
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
    }

    /// A word read from the data port.
    pub fn read_data(&mut self) -> u16 {
        self.pending = None;
        let v = match self.code & 0x0F {
            0 => {
                let a = self.addr as usize & 0xFFFE;
                (self.vram[a] as u16) << 8 | self.vram[a | 1] as u16
            }
            8 => self.cram[(self.addr as usize >> 1) & 63],
            4 => self.vsram.get((self.addr as usize >> 1) & 63).copied().unwrap_or(0),
            _ => 0,
        };
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        v
    }

    /// Sets the frame's size from the mode registers (at the start of a frame).
    pub fn latch_mode(&mut self) {
        self.frame_w = if self.h40() { 320 } else { 256 };
        self.frame_h = if self.pal && self.v30() { 240 } else { 224 };
    }

    /// Draws line `y` of the active display (M0: the backdrop colour).
    pub fn render_line(&mut self, y: usize) {
        if y >= self.frame_h {
            return;
        }
        let c = if self.display_on() { rgba(self.cram[(self.reg[7] & 63) as usize]) } else { 0xFF00_0000 };
        let w = self.frame_w;
        self.frame[y * w..(y + 1) * w].fill(c);
    }
}

/// A CRAM colour as RGBA8 (each 3-bit channel scaled to 0-255).
pub fn rgba(c: u16) -> u32 {
    let ch = |v: u16| -> u32 { ((v & 7) as u32 * 255 + 3) / 7 };
    let r = ch(c >> 1);
    let g = ch(c >> 5);
    let b = ch(c >> 9);
    0xFF00_0000 | b << 16 | g << 8 | r
}
