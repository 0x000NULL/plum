//! The VDP (315-5313), from Charles MacDonald's Sega Genesis VDP documentation and the Genesis
//! Software Manual: the ports and the 2-word command latch, VRAM/CRAM/VSRAM, the registers, the
//! status register, DMA (68000 to VDP, fill, copy), and a per-scanline renderer: planes A and B,
//! the window, full/cell/line horizontal and full/2-cell vertical scrolling, sprites (the link
//! list, the per-line sprite and pixel limits, masking), priorities, shadow/highlight, H32/H40,
//! 224/240 lines and interlace mode 2's 8x16 cells.
//!
//! Allocation-free after construction: the line buffers are fixed-size.

/// The frame buffer's largest size (H40, 240 lines, doubled by interlace mode 2).
pub const MAX_W: usize = 320;
pub const MAX_H: usize = 480;

/// A pixel being composed: colour index (palette * 16 + entry) in bits 0-5, the cell's priority
/// in bit 6 (kept for transparent pixels too: shadow/highlight reads it), "opaque" in bit 7.
const PRIO: u8 = 0x40;
const OPAQUE: u8 = 0x80;

/// A DMA the 68000 has started, waiting for the system to run it (the VDP cannot read the
/// 68000's bus itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub enum DmaRequest {
    /// 68000 memory to VRAM/CRAM/VSRAM: `words` words from `source` (a byte address).
    FromBus { source: u32, words: u32 },
}

#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Vdp {
    pub vram: Vec<u8>,
    /// 64 colours, 9-bit (----bbb-ggg-rrr-).
    pub cram: Vec<u16>,
    /// 40 vertical scroll words.
    pub vsram: Vec<u16>,
    pub reg: [u8; 24],
    /// The command latch: the first word written, waiting for the second.
    pending: Option<u16>,
    /// The access code (CD5-CD0) and address the data port uses.
    pub code: u8,
    pub addr: u16,
    /// A fill DMA waits for the next data port write.
    fill_pending: bool,
    /// A 68000-to-VDP DMA for the system to run.
    pub dma_request: Option<DmaRequest>,
    /// The picture the last frame drew, RGBA8 as u32 (R in the low byte).
    #[cfg_attr(feature = "savestate", serde(skip, default = "blank_frame"))]
    pub frame: Vec<u32>,
    pub frame_w: usize,
    pub frame_h: usize,
    /// V-interrupt pending (status bit 7, F).
    pub vint_pending: bool,
    /// H-interrupt pending.
    pub hint_pending: bool,
    /// The H-interrupt counter.
    pub hint_counter: i32,
    /// In V-blank (status bit 3) and H-blank (bit 2).
    pub vblank: bool,
    pub hblank: bool,
    /// Sprite overflow (bit 6) and collision (bit 5), cleared by a status read.
    pub sprite_overflow: bool,
    pub sprite_collision: bool,
    /// The interlace field (status bit 4).
    pub odd_frame: bool,
    pub pal: bool,
    // line buffers (not state)
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_a: Vec<u8>,
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_b: Vec<u8>,
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_s: Vec<u8>,
}

#[cfg(feature = "savestate")]
fn blank_frame() -> Vec<u32> {
    vec![0xFF00_0000; MAX_W * MAX_H]
}

#[cfg(feature = "savestate")]
fn line_buf() -> Vec<u8> {
    vec![0; MAX_W]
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
            fill_pending: false,
            dma_request: None,
            frame: vec![0xFF00_0000; MAX_W * MAX_H],
            frame_w: 320,
            frame_h: 224,
            vint_pending: false,
            hint_pending: false,
            hint_counter: 0,
            vblank: false,
            hblank: false,
            sprite_overflow: false,
            sprite_collision: false,
            odd_frame: false,
            pal,
            line_a: vec![0; MAX_W],
            line_b: vec![0; MAX_W],
            line_s: vec![0; MAX_W],
        }
    }

    // ---- mode bits ----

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
    /// H-interrupts enabled (register 0 bit 4).
    pub fn hint_enabled(&self) -> bool {
        self.reg[0] & 0x10 != 0
    }
    /// DMA enabled (register 1 bit 4).
    pub fn dma_enabled(&self) -> bool {
        self.reg[1] & 0x10 != 0
    }
    /// Interlace mode 2 (double resolution, 8x16 cells).
    pub fn interlace2(&self) -> bool {
        self.reg[12] & 0x06 == 0x06
    }
    /// Shadow/highlight.
    fn shadow_highlight(&self) -> bool {
        self.reg[12] & 0x08 != 0
    }
    /// Active display lines.
    pub fn active_lines(&self) -> u32 {
        if self.pal && self.v30() { 240 } else { 224 }
    }

    // ---- ports ----

    /// The status register. Reading it clears the command latch and the sprite flags.
    pub fn status(&mut self) -> u16 {
        let mut s = 0x3400 | 0x0200;
        if self.vint_pending {
            s |= 0x80;
        }
        if self.sprite_overflow {
            s |= 0x40;
        }
        if self.sprite_collision {
            s |= 0x20;
        }
        if self.odd_frame && self.reg[12] & 0x02 != 0 {
            s |= 0x10;
        }
        if self.vblank || !self.display_on() {
            s |= 0x08;
        }
        if self.hblank {
            s |= 0x04;
        }
        if self.fill_pending {
            s |= 0x02;
        }
        if self.pal {
            s |= 0x01;
        }
        self.pending = None;
        self.sprite_overflow = false;
        self.sprite_collision = false;
        s
    }

    /// A word written to the control port.
    pub fn write_control(&mut self, v: u16) {
        if let Some(first) = self.pending.take() {
            self.code = (self.code & 0x03) | ((v >> 2) & 0x3C) as u8;
            self.addr = (first & 0x3FFF) | (v & 3) << 14;
            if self.code & 0x20 != 0 && self.dma_enabled() {
                self.start_dma();
            }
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

    fn dma_length(&self) -> u32 {
        let n = (self.reg[20] as u32) << 8 | self.reg[19] as u32;
        if n == 0 { 0x10000 } else { n }
    }

    fn start_dma(&mut self) {
        match self.reg[23] >> 6 {
            0 | 1 => {
                let source = ((self.reg[23] as u32 & 0x7F) << 17 | (self.reg[22] as u32) << 9 | (self.reg[21] as u32) << 1) & 0xFF_FFFE;
                self.dma_request = Some(DmaRequest::FromBus { source, words: self.dma_length() });
            }
            2 => self.fill_pending = true,
            _ => self.dma_copy(),
        }
    }

    /// Runs a 68000-to-VDP DMA, `read` reading the 68000's bus.
    pub fn run_bus_dma(&mut self, source: u32, words: u32, mut read: impl FnMut(u32) -> u16) {
        // the source counter is 17 bits (16 in words): it wraps inside a 128 KB block
        let hi = source & 0xFE_0000;
        let mut lo = source & 0x1_FFFE;
        for _ in 0..words {
            let v = read(hi | lo);
            self.write_target(v);
            lo = (lo + 2) & 0x1_FFFE;
        }
        let end = (hi | lo) >> 1;
        self.reg[21] = end as u8;
        self.reg[22] = (end >> 8) as u8;
        self.reg[19] = 0;
        self.reg[20] = 0;
        self.code &= !0x20;
    }

    /// VRAM copy: length bytes from the source register's address to `addr`.
    fn dma_copy(&mut self) {
        let mut src = (self.reg[22] as u16) << 8 | self.reg[21] as u16;
        for _ in 0..self.dma_length() {
            let b = self.vram[src as usize ^ 1];
            self.vram[self.addr as usize ^ 1] = b;
            src = src.wrapping_add(1);
            self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        }
        self.reg[21] = src as u8;
        self.reg[22] = (src >> 8) as u8;
        self.reg[19] = 0;
        self.reg[20] = 0;
        self.code &= !0x20;
    }

    /// Writes a word to the target the access code selects, advancing the address.
    fn write_target(&mut self, v: u16) {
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

    /// A word written to the data port.
    pub fn write_data(&mut self, v: u16) {
        self.pending = None;
        self.write_target(v);
        if self.fill_pending {
            self.fill_pending = false;
            // the fill repeats the written word's high byte at each address (VRAM), or the word
            // (CRAM/VSRAM)
            let b = (v >> 8) as u8;
            for _ in 0..self.dma_length() {
                match self.code & 0x0F {
                    1 => self.vram[self.addr as usize ^ 1] = b,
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
            self.reg[19] = 0;
            self.reg[20] = 0;
            self.code &= !0x20;
        }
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

    // ---- timing ----

    /// Sets the frame's size from the mode registers (at the start of a frame).
    pub fn latch_mode(&mut self) {
        self.frame_w = if self.h40() { 320 } else { 256 };
        let lines = self.active_lines() as usize;
        self.frame_h = if self.interlace2() { lines * 2 } else { lines };
    }

    /// The H-interrupt counter at `line` (0 = the first active line): decremented on every
    /// active line and the first blank one, reloaded on the others; an underflow raises the
    /// H-interrupt.
    pub fn hint_line(&mut self, line: u32) {
        if line <= self.active_lines() {
            self.hint_counter -= 1;
            if self.hint_counter < 0 {
                self.hint_counter = self.reg[10] as i32;
                self.hint_pending = true;
            }
        } else {
            self.hint_counter = self.reg[10] as i32;
        }
    }

    // ---- rendering ----

    #[inline]
    fn word(&self, a: usize) -> u16 {
        (self.vram[a & 0xFFFF] as u16) << 8 | self.vram[(a + 1) & 0xFFFF] as u16
    }

    /// A tile's pixel: 4bpp, `h` the cell height (8, or 16 in interlace mode 2).
    #[inline]
    fn tile_px(&self, tile: u32, x: u32, y: u32, h: u32) -> u8 {
        let a = (tile * h * 4 + y * 4 + x / 2) as usize & 0xFFFF;
        let b = self.vram[a];
        if x & 1 == 0 { b >> 4 } else { b & 15 }
    }

    /// A name-table entry's pixel at (x, y) within its cell.
    #[inline]
    fn entry_px(&self, e: u16, x: u32, y: u32, h: u32) -> u8 {
        let x = if e & 0x0800 != 0 { 7 - x } else { x };
        let y = if e & 0x1000 != 0 { h - 1 - y } else { y };
        let c = self.tile_px((e & 0x7FF) as u32, x, y, h);
        let prio = if e & 0x8000 != 0 { PRIO } else { 0 };
        if c == 0 {
            return prio;
        }
        OPAQUE | prio | (((e >> 13) & 3) as u8) << 4 | c
    }

    fn plane_size(&self) -> (u32, u32) {
        let size = |b: u8| match b & 3 {
            1 => 64,
            3 => 128,
            _ => 32,
        };
        let w = size(self.reg[16]);
        let mut h = size(self.reg[16] >> 4);
        // the name table holds at most 4096 cells
        if w * h > 4096 {
            h = 4096 / w;
        }
        (w, h)
    }

    /// Draws a scrolled plane's line (plane A: `a`).
    fn draw_plane(&mut self, a: bool, line: u32, width: u32, cell_h: u32) {
        let base = if a { (self.reg[2] as usize & 0x38) << 10 } else { (self.reg[4] as usize & 7) << 13 };
        let (pw, ph) = self.plane_size();
        let hs_base = (self.reg[13] as usize & 0x3F) << 10;
        // the H-scroll table is indexed by the displayed line (pairs in interlace mode 2)
        let screen_line = if cell_h == 16 { line / 2 } else { line };
        let hs_line = match self.reg[11] & 3 {
            0 => 0,
            1 => screen_line & 7,
            2 => screen_line & !7,
            _ => screen_line,
        } as usize;
        let hs = (self.word(hs_base + hs_line * 4 + if a { 0 } else { 2 }) & 0x3FF) as u32;
        let column_vscroll = self.reg[11] & 4 != 0;
        let (pw_px, ph_px) = (pw * 8, ph * cell_h);
        let vmask = if cell_h == 16 { 0x7FF } else { 0x3FF };
        let full_vs = self.vsram[if a { 0 } else { 1 }] as u32 & vmask;
        for x in 0..width {
            let vs = if column_vscroll {
                let col = (x / 16) as usize;
                self.vsram[(col * 2 + if a { 0 } else { 1 }).min(39)] as u32 & vmask
            } else {
                full_vs
            };
            let px = x.wrapping_sub(hs) & (pw_px - 1);
            let py = (line + vs) % ph_px;
            let e = self.word(base + (((py / cell_h) * pw + px / 8) as usize) * 2);
            let p = self.entry_px(e, px & 7, py % cell_h, cell_h);
            if a {
                self.line_a[x as usize] = p;
            } else {
                self.line_b[x as usize] = p;
            }
        }
    }

    /// Whether screen column `x` on cell row `row` (in 8-line units) is in the window.
    fn in_window(&self, x: u32, row: u32) -> bool {
        let wv = (self.reg[18] & 0x1F) as u32;
        let in_v = if self.reg[18] & 0x80 != 0 { row >= wv } else { row < wv };
        if in_v {
            return true;
        }
        let wh = (self.reg[17] & 0x1F) as u32 * 16;
        if self.reg[17] & 0x80 != 0 { x >= wh } else { x < wh }
    }

    /// Replaces plane A with the window where the window is.
    fn draw_window(&mut self, line: u32, width: u32, cell_h: u32) {
        let h40 = self.h40();
        let base = if h40 { (self.reg[3] as usize & 0x3C) << 10 } else { (self.reg[3] as usize & 0x3E) << 10 };
        let wcells = if h40 { 64 } else { 32 };
        let screen_line = if cell_h == 16 { line / 2 } else { line };
        let row = screen_line / 8;
        for x in 0..width {
            if !self.in_window(x, row) {
                continue;
            }
            let e = self.word(base + ((line / cell_h * wcells + x / 8) as usize) * 2);
            self.line_a[x as usize] = self.entry_px(e, x & 7, line % cell_h, cell_h);
        }
    }

    /// Evaluates and draws the sprites on `line` into `line_s`.
    fn draw_sprites(&mut self, line: u32, width: u32, cell_h: u32) {
        self.line_s[..width as usize].fill(0);
        let h40 = self.h40();
        let base = if h40 { (self.reg[5] as usize & 0x7E) << 9 } else { (self.reg[5] as usize & 0x7F) << 9 };
        let (max_sprites, max_line, max_px) = if h40 { (80, 20, 320) } else { (64, 16, 256) };
        let interlace = cell_h == 16;
        let y_line = line as i32 + if interlace { 256 } else { 128 };
        let mut idx = 0usize;
        let mut count = 0;
        let mut dots = 0u32;
        let mut masked = false;
        let mut seen_nonzero_x = false;
        for _ in 0..max_sprites {
            let a = base + idx * 8;
            let ypos = (self.word(a) & if interlace { 0x3FF } else { 0x1FF }) as i32;
            let size = self.vram[(a + 2) & 0xFFFF];
            let link = (self.vram[(a + 3) & 0xFFFF] & 0x7F) as usize;
            let hs = ((size >> 2) & 3) as u32 + 1;
            let vs = (size & 3) as u32 + 1;
            let hpx = vs * cell_h;
            if y_line >= ypos && y_line < ypos + hpx as i32 {
                count += 1;
                if count > max_line {
                    self.sprite_overflow = true;
                    break;
                }
                let attr = self.word(a + 4);
                let xpos = (self.word(a + 6) & 0x1FF) as i32;
                // masking: an x = 0 sprite hides the line's later sprites, once a sprite with
                // x != 0 came before it on the line
                if xpos == 0 {
                    if seen_nonzero_x {
                        masked = true;
                    }
                } else {
                    seen_nonzero_x = true;
                }
                let row = (y_line - ypos) as u32;
                let row = if attr & 0x1000 != 0 { hpx - 1 - row } else { row };
                let (cell_y, py) = (row / cell_h, row % cell_h);
                let pal = ((attr >> 13) & 3) as u8;
                let prio = if attr & 0x8000 != 0 { PRIO } else { 0 };
                let hflip = attr & 0x0800 != 0;
                for sx in 0..hs * 8 {
                    if dots >= max_px {
                        self.sprite_overflow = true;
                        break;
                    }
                    dots += 1;
                    if masked {
                        continue;
                    }
                    let x = xpos - 128 + sx as i32;
                    if x < 0 || x >= width as i32 {
                        continue;
                    }
                    let tx = if hflip { hs * 8 - 1 - sx } else { sx };
                    let tile = (attr as u32 & 0x7FF) + (tx / 8) * vs + cell_y;
                    let c = self.tile_px(tile, tx & 7, py, cell_h);
                    if c == 0 {
                        continue;
                    }
                    let p = &mut self.line_s[x as usize];
                    if *p & OPAQUE != 0 {
                        self.sprite_collision = true;
                    } else {
                        *p = OPAQUE | prio | pal << 4 | c;
                    }
                }
                if dots >= max_px {
                    break;
                }
            }
            if link == 0 || link >= max_sprites {
                break;
            }
            idx = link;
        }
    }

    /// Draws line `y` of the active display (in interlace mode 2, `y` counts the doubled lines).
    pub fn render_line(&mut self, y: usize) {
        if y >= self.frame_h {
            return;
        }
        let w = self.frame_w;
        let row = y * w;
        let backdrop = self.reg[7] & 63;
        if !self.display_on() {
            let c = rgba(self.cram[backdrop as usize]);
            self.frame[row..row + w].fill(c);
            return;
        }
        let cell_h = if self.interlace2() { 16 } else { 8 };
        let line = y as u32;
        self.draw_plane(false, line, w as u32, cell_h);
        self.draw_plane(true, line, w as u32, cell_h);
        self.draw_window(line, w as u32, cell_h);
        self.draw_sprites(line, w as u32, cell_h);
        let sh = self.shadow_highlight();
        let left_blank = self.reg[0] & 0x20 != 0;
        for x in 0..w {
            let (a, b, s) = (self.line_a[x], self.line_b[x], self.line_s[x]);
            self.frame[row + x] =
                if left_blank && x < 8 { rgba(self.cram[backdrop as usize]) } else { self.compose(a, b, s, backdrop, sh) };
        }
    }

    /// One pixel: the highest of sprite-high, A-high, B-high, sprite-low, A-low, B-low, the
    /// backdrop; with shadow/highlight, the shadow and highlight operators (palette 3 colours
    /// 14 and 15 in sprites) and the planes' priority decide the level.
    #[inline]
    fn compose(&self, a: u8, b: u8, s: u8, backdrop: u8, sh: bool) -> u32 {
        let key = |p: u8, rank: u8| -> i32 { if p & OPAQUE == 0 { -1 } else { ((p & PRIO != 0) as i32) * 3 + rank as i32 } };
        let (kb, ka, ks) = (key(b, 0), key(a, 1), key(s, 2));
        let (mut kp, mut c) = (-1, backdrop);
        if kb > kp {
            kp = kb;
            c = b & 63;
        }
        if ka > kp {
            kp = ka;
            c = a & 63;
        }
        if !sh {
            if ks > kp {
                c = s & 63;
            }
            return rgba(self.cram[c as usize]);
        }
        // normal where a plane cell has priority, else shadowed
        let mut level = ((a | b) & PRIO != 0) as u8;
        if ks > kp {
            match s & 63 {
                0x3E => level += 1,
                0x3F => level = 0,
                sc => {
                    c = sc;
                    if s & PRIO != 0 || sc & 15 == 14 {
                        level = 1;
                    }
                }
            }
        }
        rgba_level(self.cram[c as usize], level.min(2))
    }
}

/// A CRAM colour as RGBA8.
pub fn rgba(c: u16) -> u32 {
    rgba_level(c, 1)
}

/// A CRAM colour at a shadow/highlight level (0 shadow, 1 normal, 2 highlight), on the 15-step
/// scale of the VDP's DAC: shadow c, normal 2c, highlight 7 + c (c the 3-bit channel).
pub fn rgba_level(c: u16, level: u8) -> u32 {
    let ch = |v: u16| -> u32 {
        let v = (v & 7) as u32;
        let step = match level {
            0 => v,
            1 => 2 * v,
            _ => 7 + v,
        };
        (step * 255 + 7) / 14
    };
    0xFF00_0000 | ch(c >> 9) << 16 | ch(c >> 5) << 8 | ch(c >> 1)
}
